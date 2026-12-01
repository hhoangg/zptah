//! The executor side of the desktop peers feature on the mobile host: what Settings shows and
//! changes (the peers waiting for confirmation, the confirmed rows, the deny list), the sync of
//! the server's rows, and the hand-over of a peer's call to the app (`Event::Peer`).
//!
//! The decisions that are pure data (who may send a command, the revoke sweep, the answers of
//! `peer.*`) live in `peer_access`, `peer_link::executor` and `mono::peer_commands`; the app layer
//! applies them. This file only holds the rows and the links of the host.
use super::*;
use crate::mobile::web_link::{desktop_api::ServerPeer, grants, session::clean_name};

/// A call of a confirmed peer desktop, for the app to answer with [`PeerCall::reply`]. The row is
/// the peer's current one (read when the call arrived), and the call already passed
/// `policy::authorize_peer`.
pub struct PeerCall {
    pub device: Device,
    pub flags: PeerFlags,
    pub method: String,
    pub params: Value,
    reply: oneshot::Sender<Result<Value, policy::Denial>>,
}

impl PeerCall {
    /// A call and the receiver of its answer, for driving the app's own routing in-process (the
    /// app's tests, never the transports).
    pub fn with_receiver(
        device: Device,
        flags: PeerFlags,
        method: &str,
        params: Value,
    ) -> (Self, oneshot::Receiver<Result<Value, policy::Denial>>) {
        let (reply, receive) = oneshot::channel();
        (
            Self {
                device,
                flags,
                method: method.into(),
                params,
                reply,
            },
            receive,
        )
    }

    /// Answers the call. A call nobody waits for any more is dropped.
    pub fn reply(self, result: Result<Value, policy::Denial>) {
        let _ = self.reply.send(result);
    }
}

/// A peer desktop waiting for the owner's confirmation. `name` is untrusted text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingPeer {
    pub fingerprint: String,
    pub name: String,
    pub server_device_id: String,
    /// A pending Noise session of this peer is connected right now.
    pub online: bool,
}

/// What Settings shows of the desktop peers feature.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PeerStatus {
    pub flags: PeerFlags,
    /// Confirmed peers (rows of kind `Peer`).
    pub rows: Vec<Device>,
    pub pending: Vec<PendingPeer>,
    /// Peers the owner revoked here, newest last.
    pub denied: Vec<peer_access::PeerDenyEntry>,
    /// The server peer ids (lowercase) of the peers whose socket is joined to the room right
    /// now, from the relay's `peer` control event. A presence hint only: never an authorization.
    /// Use [`PeerStatus::is_online`].
    pub online: Vec<String>,
}

impl PeerStatus {
    /// Whether the relay says the peer behind `row` has a socket in this desktop's room.
    pub fn is_online(&self, row: &Device) -> bool {
        row.server_device_id.as_deref().is_some_and(|id| {
            self.online
                .iter()
                .any(|online| online.eq_ignore_ascii_case(id))
        })
    }
}

/// The start permissions of one peer row (phase 5), both off by default. Both need `control`, and
/// creating a Mono needs starting: [`PeerStartGrant::effective`] drops what the permission does not
/// allow, so a Read row or a row without starts never keeps either flag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeerStartGrant {
    pub accept_starts: bool,
    pub accept_mono_create: bool,
    /// Phase 6: the row may deliver a text straight to a session no Mono owns. Needs `control`
    /// and is independent of starts: [`PeerStartGrant::effective`] drops it on a Read row.
    pub accept_direct: bool,
}

impl PeerStartGrant {
    pub fn effective(self, permission: Permission) -> Self {
        let starts = self.accept_starts && permission == Permission::Control;
        Self {
            accept_starts: starts,
            accept_mono_create: starts && self.accept_mono_create,
            accept_direct: self.accept_direct && permission == Permission::Control,
        }
    }
}

/// How long the app has to answer a peer's call. It is shorter than the primary's
/// `CALL_TIMEOUT`, so the primary reads the "busy" answer of a timeout (which it treats as
/// unknown for a send) instead of timing out first.
const PEER_REPLY_WAIT: Duration = Duration::from_secs(15);

impl MobileHost {
    /// The peers, for Settings. One short lock, no I/O.
    pub fn peer_status(&self) -> PeerStatus {
        let (flags, rows, denied) = self
            .inner
            .lock()
            .map(|inner| {
                (
                    inner.config.peers,
                    inner
                        .config
                        .devices
                        .iter()
                        .filter(|device| device.kind == DeviceKind::Peer)
                        .cloned()
                        .collect(),
                    inner.config.peer_denylist.entries().to_vec(),
                )
            })
            .unwrap_or_default();
        let online = self.web.online_fingerprints();
        let pending = self
            .web
            .pending_peers()
            .list()
            .into_iter()
            .map(|(fingerprint, grant)| PendingPeer {
                online: online.contains(&fingerprint),
                fingerprint,
                name: grant.name,
                server_device_id: grant.server_device_id,
            })
            .collect();
        PeerStatus {
            flags,
            rows,
            pending,
            denied,
            online: self.web.peers_online(),
        }
    }

    /// A counter that changes whenever a peer joins or leaves the room (the relay's `peer`
    /// control event), for the app to refresh Settings without polling. `changed().await` on the
    /// receiver is the hook; the value itself means nothing.
    pub fn peer_presence_changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.web.subscribe_peer_presence()
    }

    /// Sends an unsolicited push envelope (see `peer_wire::push_envelope`, [`PushStatus::envelope`]
    /// and [`CommandNotice::envelope`]) over the web link to the ready sessions of kind `Peer`:
    /// the ones of the peer `peer_id` (its server peer id), or every ready peer for `None`.
    /// Best effort: with no link running, or no ready session, nothing happens. The app decides
    /// who may be told (`executor::push_targets`) and how often (`PushLimiter`); the link only
    /// delivers to peers that are still confirmed and enabled, and writes the audit line.
    ///
    /// [`PushStatus::envelope`]: crate::mobile::peer_wire::PushStatus::envelope
    /// [`CommandNotice::envelope`]: crate::mobile::peer_wire::CommandNotice::envelope
    pub fn peer_push(&self, peer_id: Option<&str>, envelope: Value) {
        self.web.command(LinkCommand::PeerPush {
            peer_id: peer_id.map(str::to_owned),
            envelope: Box::new(envelope),
        });
    }

    /// The confirmed peer row with this server peer id, if there is one.
    pub fn peer_row(&self, peer_id: &str) -> Option<Device> {
        let inner = self.inner.lock().ok()?;
        inner
            .config
            .devices
            .iter()
            .find(|device| {
                device.kind == DeviceKind::Peer
                    && device
                        .server_device_id
                        .as_deref()
                        .is_some_and(|id| id.eq_ignore_ascii_case(peer_id))
            })
            .cloned()
    }

    /// Confirms the pending peer with this fingerprint. The selection is required: at least one
    /// project and one Mono. `accept_commands` counts only with `control`. The server hears
    /// `confirmed`.
    pub fn peer_confirm(
        &self,
        fingerprint: &str,
        permission: Permission,
        projects: Vec<String>,
        monos: Vec<String>,
        accept_commands: bool,
    ) -> Result<Device, String> {
        self.peer_confirm_with(
            fingerprint,
            permission,
            projects,
            monos,
            accept_commands,
            PeerStartGrant::default(),
        )
    }

    /// [`MobileHost::peer_confirm`] with the start permissions of the row.
    pub fn peer_confirm_with(
        &self,
        fingerprint: &str,
        permission: Permission,
        projects: Vec<String>,
        monos: Vec<String>,
        accept_commands: bool,
        starts: PeerStartGrant,
    ) -> Result<Device, String> {
        let starts = starts.effective(permission);
        if projects.is_empty() || monos.is_empty() {
            return Err("Pick at least one Mono and one project for this desktop".into());
        }
        let device = {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            if !inner.config.peers.enabled {
                return Err("Desktop peers are turned off".into());
            }
            let grant = self
                .web
                .pending_peers()
                .get(fingerprint)
                .ok_or("Unknown desktop: it is not waiting for confirmation")?;
            if inner.config.peer_denylist.contains(fingerprint) {
                return Err("This desktop was revoked here. Allow it again first".into());
            }
            let taken = inner.config.devices.iter().any(|device| {
                device.fingerprint == fingerprint
                    || (device.kind == DeviceKind::Peer
                        && device
                            .server_device_id
                            .as_deref()
                            .is_some_and(|id| id.eq_ignore_ascii_case(&grant.server_device_id)))
            });
            if taken {
                return Err("This desktop is already paired".into());
            }
            let device = Device {
                id: uuid::Uuid::new_v4().to_string(),
                name: clean_name(&grant.name),
                fingerprint: fingerprint.to_owned(),
                push: None,
                kind: DeviceKind::Peer,
                permission,
                projects: Some(projects),
                monos: Some(monos),
                server_device_id: Some(grant.server_device_id),
                created_at: Some(now()),
                last_seen: None,
                accept_commands: accept_commands && permission == Permission::Control,
                read_sessions: false,
                accept_starts: starts.accept_starts,
                accept_mono_create: starts.accept_mono_create,
                created_monos: Vec::new(),
                accept_direct: starts.accept_direct,
            };
            let mut config = inner.config.clone();
            config.devices.push(device.clone());
            self.save(&config)?;
            inner.config = config;
            self.web.pending_peers().remove(fingerprint);
            device
        };
        audit_device(audit::Lifecycle::Confirm, &device, None);
        self.web.command(LinkCommand::Confirm {
            fingerprint: fingerprint.to_owned(),
            device: Box::new(device.clone()),
        });
        self.report_peer_async(
            device.server_device_id.clone(),
            "confirmed",
            Some(permission),
        );
        Ok(device)
    }

    /// Changes what a confirmed peer may see and do. The selection stays required. Its live
    /// sessions get a fresh state (which carries the `readSessions` capability when
    /// `read_sessions` is on) and the server hears the permission.
    ///
    /// `read_sessions` is the owner's "Allow session reads" switch: it lets the peer call
    /// `peer.readSession` (the text of the last exchanges of the sessions it can see). It counts
    /// for `read` and `control` alike. Only this method sets it, never the server or the primary.
    pub fn peer_set_access(
        &self,
        device_id: &str,
        permission: Permission,
        projects: Vec<String>,
        monos: Vec<String>,
        accept_commands: bool,
        read_sessions: bool,
    ) -> Result<Device, String> {
        self.peer_set_access_with(
            device_id,
            permission,
            projects,
            monos,
            accept_commands,
            read_sessions,
            None,
        )
    }

    /// [`MobileHost::peer_set_access`] that also sets the start permissions of the row. `None`
    /// keeps the row's current start flags (and still clears them when the permission is no longer
    /// `control`). Only the owner's Settings calls this; no peer method reaches it.
    #[allow(clippy::too_many_arguments)]
    pub fn peer_set_access_with(
        &self,
        device_id: &str,
        permission: Permission,
        projects: Vec<String>,
        monos: Vec<String>,
        accept_commands: bool,
        read_sessions: bool,
        starts: Option<PeerStartGrant>,
    ) -> Result<Device, String> {
        if projects.is_empty() || monos.is_empty() {
            return Err("Pick at least one Mono and one project for this desktop".into());
        }
        let device = {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            let mut config = inner.config.clone();
            let device = config
                .devices
                .iter_mut()
                .find(|device| device.id == device_id && device.kind == DeviceKind::Peer)
                .ok_or("That desktop is no longer paired")?;
            device.permission = permission;
            device.projects = Some(projects);
            device.monos = Some(monos);
            device.accept_commands = accept_commands && permission == Permission::Control;
            device.read_sessions = read_sessions;
            let starts = starts
                .unwrap_or(PeerStartGrant {
                    accept_starts: device.accept_starts,
                    accept_mono_create: device.accept_mono_create,
                    accept_direct: device.accept_direct,
                })
                .effective(permission);
            device.accept_starts = starts.accept_starts;
            device.accept_mono_create = starts.accept_mono_create;
            device.accept_direct = starts.accept_direct;
            let device = device.clone();
            self.save(&config)?;
            inner.config = config;
            close_device_watches(&mut inner, &device.fingerprint);
            device
        };
        audit_device(
            audit::Lifecycle::PermissionChange,
            &device,
            Some(desktop_api::permission_name(permission)),
        );
        self.web.command(LinkCommand::Resend {
            fingerprint: device.fingerprint.clone(),
        });
        self.report_peer_async(
            device.server_device_id.clone(),
            "confirmed",
            Some(permission),
        );
        Ok(device)
    }

    /// Adds a Mono this executor just created for the peer `peer_id` to that row's Mono
    /// selection and remembers it in `created_monos`. This is an executor-side action: the app
    /// calls it after it created the Mono, and no peer request can name an id for it. It checks the
    /// row again under the lock (confirmed, `control`, the executor's start switch, the row's start
    /// and create flags) and the cap of `max` created Monos that still exist (`alive`), so a
    /// revoke or a toggle that raced the creation wins. Returns the row.
    pub fn peer_grant_created_mono(
        &self,
        peer_id: &str,
        mono_id: &str,
        alive: &[String],
        max: usize,
    ) -> Result<Device, String> {
        let mut inner = self.inner.lock().map_err(unavailable)?;
        let mut config = inner.config.clone();
        let flags = config.peers;
        let denied = config.peer_denylist.clone();
        let device = config
            .devices
            .iter_mut()
            .find(|device| {
                device.kind == DeviceKind::Peer
                    && device
                        .server_device_id
                        .as_deref()
                        .is_some_and(|id| id.eq_ignore_ascii_case(peer_id))
            })
            .ok_or("That desktop is no longer paired")?;
        crate::mono::peer_commands::grant_created_mono(
            device, &flags, &denied, mono_id, alive, max,
        )?;
        let device = device.clone();
        self.save(&config)?;
        inner.config = config;
        // The live sessions of this peer get a fresh state, as for any change of its selection.
        close_device_watches(&mut inner, &device.fingerprint);
        drop(inner);
        self.web.command(LinkCommand::Resend {
            fingerprint: device.fingerprint.clone(),
        });
        Ok(device)
    }

    /// Refuses the pending peer: its fingerprint goes on the deny list, its live session ends
    /// and the server hears `revoked`.
    pub fn peer_deny_pending(&self, fingerprint: &str) -> Result<(), String> {
        let grant = self
            .web
            .pending_peers()
            .get(fingerprint)
            .ok_or("Unknown desktop: it is not waiting for confirmation")?;
        {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            let mut config = inner.config.clone();
            config.peer_denylist.add(fingerprint, now());
            self.save(&config)?;
            inner.config = config;
            self.web.pending_peers().remove(fingerprint);
        }
        audit::record_lifecycle(
            audit::Lifecycle::Deny,
            &grant.server_device_id,
            fingerprint,
            Transport::Peer,
            None,
        );
        self.web.command(LinkCommand::Deny {
            fingerprint: fingerprint.to_owned(),
        });
        self.report_peer_async(Some(grant.server_device_id), "revoked", None);
        Ok(())
    }

    /// Revokes a confirmed peer at once: the row goes, the fingerprint is denied, the live
    /// sessions end (BYE) and the server hears `revoked` (best effort, so it works offline).
    /// The caller runs the revoke sweep with the returned row.
    pub fn peer_revoke(&self, device_id: &str) -> Result<Device, String> {
        let removed = {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            let mut config = inner.config.clone();
            let position = config
                .devices
                .iter()
                .position(|device| device.id == device_id && device.kind == DeviceKind::Peer)
                .ok_or("That desktop is no longer paired")?;
            let removed = config.devices.remove(position);
            config.peer_denylist.add(&removed.fingerprint, now());
            self.save(&config)?;
            inner.config = config;
            close_device_watches(&mut inner, &removed.fingerprint);
            removed
        };
        audit_device(audit::Lifecycle::Revoke, &removed, None);
        self.web.command(LinkCommand::Revoke {
            fingerprint: removed.fingerprint.clone(),
        });
        self.report_peer_async(removed.server_device_id.clone(), "revoked", None);
        Ok(removed)
    }

    /// Ends every live peer session (BYE), for the feature switch. The rows stay for
    /// re-enabling. The caller runs the revoke sweep of every peer.
    pub fn peer_close_all(&self) {
        let mut fingerprints: Vec<String> = self
            .inner
            .lock()
            .map(|inner| {
                inner
                    .config
                    .devices
                    .iter()
                    .filter(|device| device.kind == DeviceKind::Peer)
                    .map(|device| device.fingerprint.clone())
                    .collect()
            })
            .unwrap_or_default();
        fingerprints.extend(
            self.web
                .pending_peers()
                .list()
                .into_iter()
                .map(|(fingerprint, _)| fingerprint),
        );
        for fingerprint in fingerprints {
            self.web.command(LinkCommand::Revoke { fingerprint });
        }
    }

    /// Reports a peer state to the server on a background thread, as `report_async` does for a
    /// device. A report that fails is repeated by the next sync, which compares the server's
    /// state with the rows.
    fn report_peer_async(
        &self,
        peer_id: Option<String>,
        state: &'static str,
        permission: Option<Permission>,
    ) {
        let Some(peer_id) = peer_id else {
            return;
        };
        let host = self.clone();
        let _ = std::thread::Builder::new()
            .name("monocode-peer-report".into())
            .spawn(move || {
                let Ok(database) = host.web_database() else {
                    return;
                };
                let Ok(Some(identity)) = identity_store::load_web(
                    &database,
                    &identity_store::web_account_for(&host.path),
                ) else {
                    return;
                };
                let Ok(base) = desktop_api::base_url(&identity.relay_url, cfg!(debug_assertions))
                else {
                    return;
                };
                let answer = desktop_api::report_peer_state(
                    &base,
                    &identity.desktop_token,
                    &peer_id,
                    state,
                    permission,
                );
                if answer == Ok(desktop_api::Reported::Gone) {
                    host.web.command(LinkCommand::SyncGrants);
                }
            });
    }

    /// Applies the server's peer rows of this desktop as an executor (the sync of the grants):
    /// a pending row becomes a pending peer, a revoked row (or one the server no longer lists)
    /// loses its local row, and a row whose key changed is dropped so the new key waits for
    /// confirmation. Every fingerprint is computed here from the public key, never taken from the
    /// server. Returns what to report back to the server.
    pub(crate) fn apply_server_peers(
        &self,
        peers: &[ServerPeer],
        unreadable: &[String],
        generation: u64,
    ) -> Vec<Report> {
        let own = self.web.status(false, Vec::new()).desktop_id;
        let Some(own) = own else {
            return Vec::new();
        };
        let mut reports: Vec<Report> = Vec::new();
        let mut commands: Vec<LinkCommand> = Vec::new();
        let mut audits: Vec<(audit::Lifecycle, String, String, &'static str)> = Vec::new();
        {
            let Ok(mut inner) = self.inner.lock() else {
                return reports;
            };
            if self.web.generation() != generation {
                return reports;
            }
            let mut config = inner.config.clone();
            let by_server_id = |config: &Config, id: &str| {
                config
                    .devices
                    .iter()
                    .find(|row| {
                        row.kind == DeviceKind::Peer
                            && row
                                .server_device_id
                                .as_deref()
                                .is_some_and(|row_id| row_id.eq_ignore_ascii_case(id))
                    })
                    .cloned()
            };
            let mut remove: Vec<String> = Vec::new();
            let mut pending: Vec<(String, String, String)> = Vec::new();
            for peer in peers.iter().filter(|p| p.executor_desktop_id == own) {
                let Some(fingerprint) = grants::grant_fingerprint(&peer.public_key) else {
                    continue;
                };
                // A row whose key does not match the server's own claim is not trusted at all.
                if !peer.fingerprint.eq_ignore_ascii_case(&fingerprint) {
                    continue;
                }
                let row = by_server_id(&config, &peer.peer_id);
                match peer.state.as_str() {
                    "pending" => {
                        if config.peer_denylist.contains(&fingerprint) {
                            reports.push((peer.peer_id.clone(), "revoked", None));
                            continue;
                        }
                        match row {
                            // The same key still pending on the server: report it confirmed again.
                            Some(row) if row.fingerprint == fingerprint => {
                                reports.push((
                                    peer.peer_id.clone(),
                                    "confirmed",
                                    Some(row.permission),
                                ));
                            }
                            // A changed key is a new pending peer: the old row goes.
                            Some(row) => {
                                remove.push(row.id.clone());
                                pending.push((
                                    fingerprint,
                                    clean_name(&peer.name),
                                    peer.peer_id.clone(),
                                ));
                            }
                            None => pending.push((
                                fingerprint,
                                clean_name(&peer.name),
                                peer.peer_id.clone(),
                            )),
                        }
                    }
                    "revoked" => {
                        if let Some(row) = row {
                            remove.push(row.id.clone());
                        }
                    }
                    "confirmed" => match row {
                        None => reports.push((peer.peer_id.clone(), "pending", None)),
                        Some(row) if row.fingerprint != fingerprint => {}
                        Some(row) => {
                            if peer.permission != Some(row.permission) {
                                reports.push((
                                    peer.peer_id.clone(),
                                    "confirmed",
                                    Some(row.permission),
                                ));
                            }
                        }
                    },
                    _ => {}
                }
            }
            // A row the server no longer lists at all was deleted there: it goes too.
            for row in config.devices.iter().filter(|d| d.kind == DeviceKind::Peer) {
                let Some(id) = row.server_device_id.as_deref() else {
                    continue;
                };
                let listed = peers
                    .iter()
                    .map(|peer| peer.peer_id.as_str())
                    .chain(unreadable.iter().map(String::as_str))
                    .any(|listed| listed.eq_ignore_ascii_case(id));
                if !listed && !remove.contains(&row.id) {
                    remove.push(row.id.clone());
                }
            }
            let mut closing: Vec<String> = Vec::new();
            for row_id in &remove {
                if let Some(position) = config.devices.iter().position(|d| &d.id == row_id) {
                    let removed = config.devices.remove(position);
                    audits.push((
                        audit::Lifecycle::Revoke,
                        removed.id.clone(),
                        removed.fingerprint.clone(),
                        "server",
                    ));
                    closing.push(removed.fingerprint.clone());
                    commands.push(LinkCommand::Revoke {
                        fingerprint: removed.fingerprint,
                    });
                }
            }
            if config.devices != inner.config.devices {
                if self.save(&config).is_err() {
                    return Vec::new();
                }
                inner.config = config;
                for fingerprint in &closing {
                    close_device_watches(&mut inner, fingerprint);
                }
            }
            // Replaced under the lock `peer_confirm` takes, so a peer confirmed meanwhile is not
            // listed again.
            let confirmed: Vec<String> = inner
                .config
                .devices
                .iter()
                .map(|device| device.fingerprint.clone())
                .collect();
            pending.retain(|(fingerprint, _, _)| !confirmed.contains(fingerprint));
            self.web.pending_peers().replace(pending);
        }
        for (kind, id, fingerprint, detail) in audits {
            audit::record_lifecycle(kind, &id, &fingerprint, Transport::Peer, Some(detail));
        }
        for command in commands {
            self.web.command(command);
        }
        reports
    }

    /// Hands a peer's call to the app. The row is read again here (the session's copy may be
    /// stale): the feature must be on, the fingerprint off the deny list and the row confirmed;
    /// then `policy::authorize_peer` runs. Only then does the app see the call.
    pub(crate) async fn peer_call(
        &self,
        session: &Device,
        envelope: Value,
    ) -> Result<Value, policy::Denial> {
        use policy::{Code, Denial};
        if envelope["version"] != VERSION {
            return Err(Denial::new(Code::Unsupported));
        }
        let method = envelope["method"]
            .as_str()
            .ok_or_else(|| Denial::new(Code::Unsupported))?
            .to_owned();
        let params = envelope["params"].clone();
        if !params.is_object() {
            return Err(Denial::new(Code::Unsupported));
        }
        let (row, flags) = {
            let inner = self.inner.lock().map_err(|_| Denial::new(Code::Busy))?;
            if !inner.config.web_enabled || !inner.config.peers.enabled {
                return Err(Denial::new(Code::Disabled));
            }
            let row = inner
                .config
                .devices
                .iter()
                .find(|device| {
                    device.kind == DeviceKind::Peer
                        && device.fingerprint == session.fingerprint
                        && device.server_device_id == session.server_device_id
                })
                .cloned()
                .filter(|device| !inner.config.peer_denylist.contains(&device.fingerprint))
                .ok_or_else(|| Denial::new(Code::Revoked))?;
            (row, inner.config.peers)
        };
        if let Err(denial) = policy::authorize_peer(&row, &method, &params, &flags) {
            let mut event =
                AuditEvent::for_call(&row.fingerprint, Transport::Peer, &method, &envelope);
            event.outcome = Outcome::Denied(denial.code);
            audit::record(&device_context(&row), &event);
            return Err(denial);
        }
        let (reply, receive) = oneshot::channel();
        let sent = self
            .events
            .try_send(Event::Peer(PeerCall {
                device: row,
                flags,
                method,
                params,
                reply,
            }))
            .is_ok();
        if !sent {
            return Err(Denial::new(Code::Busy));
        }
        match tokio::time::timeout(PEER_REPLY_WAIT, receive).await {
            Ok(Ok(result)) => result,
            // No answer in time: the app may still have taken the call, so this is a "busy" the
            // primary reads as unknown for a send, not as a refusal.
            _ => Err(Denial::new(Code::Busy)),
        }
    }
}

#[cfg(test)]
mod reply_wait_tests {
    #[test]
    fn the_executor_gives_up_before_the_primary_does() {
        assert!(
            super::PEER_REPLY_WAIT < crate::mobile::peer_link::client::CALL_TIMEOUT,
            "the executor must answer before the primary's call timeout"
        );
    }
}
