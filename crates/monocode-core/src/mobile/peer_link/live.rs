//! The real pieces under the primary's peer links: the object-safe [`PeerConn`] the app holds,
//! and [`RelayTransport`], the relay WebSocket (`GET /relay/peer/:executorId` with the peer
//! token) behind the [`PeerTransport`] trait.
//!
//! The socket runs as a task on the mobile host's runtime. The link never blocks on it: the
//! task feeds a queue that [`PeerTransport::poll`] drains, and [`PeerTransport::send`] only
//! hands bytes to the task. The ping, the read deadline and the close handling follow
//! `web_link::relay`. Nothing here logs frame bytes, plaintext or the token.
use super::client::{
    CallError, CallId, Ended, Inbound, LinkConfig, LinkEvent, LinkTiming, PeerLink, PeerTransport,
};
use super::store::{ExecutorLink, KeyCheck, PeerLinks};
use super::{LinkState, PrimaryIdentity};
use crate::mobile::host::MobileHost;
use crate::mobile::policy::Permission;
use crate::mobile::web_link::desktop_api;
use crate::mobile::web_link::frame::{Frame, MAX_FRAME_SIZE, PEER_CHANNEL_MIN};
use crate::mobile::web_link::relay::{connect, End};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{
    mpsc::{channel, Receiver},
    Arc,
};
use std::time::Duration;
use tokio::{sync::mpsc, task::JoinHandle, time::Instant};
use tokio_tungstenite::tungstenite::Message;
use zeroize::Zeroizing;

/// How often the relay is pinged while the link is up, and how long it may stay silent.
const PING: Duration = Duration::from_secs(30);
const READ_DEADLINE: Duration = Duration::from_secs(90);

/// One link of the primary as the app holds it. [`PeerLink`] implements it over any transport;
/// a test implements it with a script.
pub trait PeerConn {
    fn state(&self) -> LinkState;
    /// The permission the executor reported when it confirmed this primary.
    fn permission(&self) -> Option<Permission>;
    /// Whether the executor allows `peer.readSession` on this link now (the link is `Connected`
    /// and its last `confirmed` state carried `readSessions`).
    fn can_read_sessions(&self) -> bool {
        false
    }
    fn start(&mut self, now_ms: u64) -> Vec<LinkEvent>;
    fn stop(&mut self) -> Vec<LinkEvent>;
    fn poll(&mut self, now_ms: u64) -> Vec<LinkEvent>;
    /// Sends one `peer.*` call; see [`PeerLink::call`].
    fn call(
        &mut self,
        method: &str,
        params: Value,
        now_ms: u64,
    ) -> Result<(CallId, Vec<LinkEvent>), CallError>;
    /// The time of the next thing the link wants to do on its own, for a caller that sleeps.
    fn next_wake(&self) -> Option<u64> {
        None
    }
}

impl<T: PeerTransport> PeerConn for PeerLink<T> {
    fn state(&self) -> LinkState {
        PeerLink::state(self)
    }
    fn permission(&self) -> Option<Permission> {
        PeerLink::permission(self)
    }
    fn can_read_sessions(&self) -> bool {
        PeerLink::can_read_sessions(self)
    }
    fn start(&mut self, now_ms: u64) -> Vec<LinkEvent> {
        PeerLink::start(self, now_ms)
    }
    fn stop(&mut self) -> Vec<LinkEvent> {
        PeerLink::stop(self)
    }
    fn poll(&mut self, now_ms: u64) -> Vec<LinkEvent> {
        PeerLink::poll(self, now_ms)
    }
    fn call(
        &mut self,
        method: &str,
        params: Value,
        now_ms: u64,
    ) -> Result<(CallId, Vec<LinkEvent>), CallError> {
        PeerLink::call(self, method, params, now_ms)
    }
    fn next_wake(&self) -> Option<u64> {
        PeerLink::next_wake(self)
    }
}

/// The relay socket of one link.
pub struct RelayTransport {
    runtime: tokio::runtime::Handle,
    url: String,
    token: Arc<Zeroizing<String>>,
    inbound: Option<Receiver<Inbound>>,
    outbound: Option<mpsc::UnboundedSender<Vec<u8>>>,
    task: Option<JoinHandle<()>>,
}

impl RelayTransport {
    pub fn new(runtime: tokio::runtime::Handle, url: String, token: Zeroizing<String>) -> Self {
        Self {
            runtime,
            url,
            token: Arc::new(token),
            inbound: None,
            outbound: None,
            task: None,
        }
    }
}

fn ended_of(end: End) -> Ended {
    match end {
        End::Closed(code) => Ended::Closed(code),
        End::Lost => Ended::Lost,
        End::Unauthorized => Ended::Unauthorized,
    }
}

async fn run_socket(
    url: String,
    token: Arc<Zeroizing<String>>,
    events: std::sync::mpsc::Sender<Inbound>,
    mut out_rx: mpsc::UnboundedReceiver<Vec<u8>>,
) {
    let socket = match connect(&url, &token).await {
        Ok(socket) => socket,
        Err(end) => {
            let _ = events.send(Inbound::Closed(ended_of(end)));
            return;
        }
    };
    if events.send(Inbound::Connected).is_err() {
        return;
    }
    let (mut sink, mut stream) = socket.split();
    let started = Instant::now();
    let mut ping = tokio::time::interval_at(started + PING, PING);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_read = Instant::now();
    let ended = loop {
        tokio::select! {
            biased;
            message = stream.next() => match message {
                None | Some(Err(_)) => break Ended::Lost,
                Some(Ok(Message::Close(frame))) => {
                    break Ended::Closed(frame.map(|frame| u16::from(frame.code)));
                }
                Some(Ok(Message::Binary(bytes))) => {
                    last_read = Instant::now();
                    // A frame that does not decode is dropped, as the web link drops it.
                    if bytes.len() <= MAX_FRAME_SIZE {
                        if let Ok(frame) = Frame::decode(&bytes) {
                            if events.send(Inbound::Frame(frame)).is_err() {
                                return;
                            }
                        }
                    }
                }
                Some(Ok(_)) => last_read = Instant::now(),
            },
            _ = tokio::time::sleep_until(last_read + READ_DEADLINE) => break Ended::Lost,
            out = out_rx.recv() => match out {
                Some(bytes) => {
                    if sink.send(Message::Binary(bytes.into())).await.is_err() {
                        break Ended::Lost;
                    }
                }
                // The link dropped its end: nothing more to say, and nobody to tell.
                None => {
                    let _ = sink.close().await;
                    return;
                }
            },
            _ = ping.tick() => {
                if sink.send(Message::text("ping")).await.is_err() {
                    break Ended::Lost;
                }
            }
        }
    };
    let _ = events.send(Inbound::Closed(ended));
}

impl PeerTransport for RelayTransport {
    fn begin_connect(&mut self) {
        self.close();
        let (events_tx, events_rx) = channel();
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let task = self.runtime.spawn(run_socket(
            self.url.clone(),
            self.token.clone(),
            events_tx,
            out_rx,
        ));
        self.inbound = Some(events_rx);
        self.outbound = Some(out_tx);
        self.task = Some(task);
    }

    fn send(&mut self, frame: Frame) -> Result<(), Ended> {
        let bytes = frame.encode().map_err(|_| Ended::Lost)?;
        self.outbound
            .as_ref()
            .ok_or(Ended::Lost)?
            .send(bytes)
            .map_err(|_| Ended::Lost)
    }

    fn poll(&mut self) -> Option<Inbound> {
        self.inbound.as_ref()?.try_recv().ok()
    }

    fn close(&mut self) {
        self.outbound = None;
        self.inbound = None;
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl Drop for RelayTransport {
    fn drop(&mut self) {
        self.close();
    }
}

/// A channel of the peer range for a new link, random so two primaries never share one.
fn peer_channel() -> u16 {
    PEER_CHANNEL_MIN | (rand::random::<u16>() & !PEER_CHANNEL_MIN)
}

/// What a primary needs to dial: its own identity and the sealed peer token of each of its
/// links. Read off the UI thread by [`sync_primary`]; the secrets are wiped on drop.
pub struct PrimaryPrep {
    pub identity: PrimaryIdentity,
    /// Sealed peer tokens by peer id.
    pub tokens: HashMap<String, Zeroizing<String>>,
}

impl std::fmt::Debug for PrimaryPrep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrimaryPrep")
            .field("identity", &self.identity)
            .field("tokens", &self.tokens.len())
            .finish()
    }
}

/// Builds the live link of `executor` for this primary, over the relay. The pinned key is the
/// one the app vetted with `PeerLinks::observe_key`; without one, or without a sealed token,
/// nothing is dialed. The caller starts the link.
pub fn open_link(
    host: &MobileHost,
    prep: &PrimaryPrep,
    executor: &ExecutorLink,
) -> Result<Box<dyn PeerConn>, String> {
    if executor.key_blocked || executor.revoked {
        return Err("This link needs a new pairing".into());
    }
    let peer_id = executor
        .peer_id
        .as_deref()
        .ok_or("This link has no peer id")?;
    let token = prep
        .tokens
        .get(peer_id)
        .ok_or("This link has no peer token; link the desktop again")?
        .clone();
    let peer_uuid = uuid::Uuid::parse_str(peer_id).map_err(|_| "The peer id is invalid")?;
    let executor_uuid =
        uuid::Uuid::parse_str(&executor.desktop_id).map_err(|_| "The desktop id is invalid")?;
    let executor_public = executor
        .pinned_key()
        .ok_or("The other desktop's key is not known yet")?;
    let url = desktop_api::peer_relay_url(
        &prep.identity.base,
        &executor_uuid.hyphenated().to_string(),
        cfg!(debug_assertions),
    )?;
    let runtime = host.runtime()?.handle().clone();
    let config = LinkConfig {
        primary_private: prep.identity.static_private.clone(),
        executor_public,
        desktop_id: *executor_uuid.as_bytes(),
        peer_id: *peer_uuid.as_bytes(),
        channel: peer_channel(),
        primary_name: prep.identity.name.clone(),
        timing: LinkTiming::default(),
    };
    let transport = RelayTransport::new(runtime, url, token);
    let link = PeerLink::new(config, transport).map_err(|_| "The link channel is invalid")?;
    Ok(Box::new(link))
}

// ---- The grant sync of the primary ----

/// One `desktop_peers` row where this desktop is the primary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrimaryRow {
    pub peer_id: String,
    pub desktop_id: String,
    /// The executor's name, untrusted text.
    pub name: String,
    /// `pending`, `confirmed` or `revoked`.
    pub state: String,
    pub permission: Option<Permission>,
    /// The executor's public key from the server's directory.
    pub executor_key: Option<[u8; 32]>,
}

/// What one sync of the primary's rows found.
#[derive(Debug, Default)]
pub struct PrimarySync {
    /// This desktop's identity and sealed tokens; `None` when it is not paired with the web app.
    pub prep: Option<PrimaryPrep>,
    /// What the owner should read when something went wrong or was claimed.
    pub notice: Option<String>,
    /// The server's list was read: a link it does not list is gone.
    pub fetched: bool,
    pub rows: Vec<PrimaryRow>,
    /// Peer ids the server listed but this build could not read: never dropped.
    pub unreadable: Vec<String>,
    /// Peer ids whose claim ticket was exchanged in this sync.
    pub claimed: Vec<String>,
}

/// Reads the rows of this primary from the server, claims the ticket the owner pasted (for the
/// first row that accepts it), seals the new peer token, loads the sealed tokens of the links
/// and wipes those of links the server revoked or no longer lists. Blocking (HTTP and the
/// sealed store): run it off the UI thread.
pub fn sync_primary(host: &MobileHost, links: &PeerLinks, ticket: Option<&str>) -> PrimarySync {
    let mut out = PrimarySync::default();
    let identity = match host.primary_identity() {
        Ok(Some(identity)) => identity,
        Ok(None) => {
            out.notice = Some("Pair this desktop with the web app first".into());
            return out;
        }
        Err(error) => {
            out.notice = Some(error);
            return out;
        }
    };
    let listed = desktop_api::desktop_peers(&identity.base, &identity.desktop_token);
    let (peers, unreadable) = match listed {
        Ok(listed) => listed,
        Err(error) => {
            out.notice = Some(error);
            out.prep = Some(PrimaryPrep {
                identity,
                tokens: HashMap::new(),
            });
            return out;
        }
    };
    out.fetched = true;
    out.unreadable = unreadable;
    let mine: Vec<_> = peers
        .into_iter()
        .filter(|peer| peer.primary_desktop_id == identity.desktop_id)
        .collect();
    let mut tokens: HashMap<String, Zeroizing<String>> = HashMap::new();
    let mut ticket = ticket.map(str::trim).filter(|t| !t.is_empty());
    let mut tried = false;
    for peer in &mine {
        let key = peer
            .executor_public_key
            .as_deref()
            .and_then(|key| URL_SAFE_NO_PAD.decode(key).ok())
            .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok());
        out.rows.push(PrimaryRow {
            peer_id: peer.peer_id.clone(),
            desktop_id: peer.executor_desktop_id.clone(),
            name: peer.executor_name.clone(),
            state: peer.state.clone(),
            permission: peer.permission,
            executor_key: key,
        });
        if peer.state == "revoked" {
            let _ = host.wipe_peer_token(&peer.peer_id);
            continue;
        }
        let mut sealed = host.load_peer_token(&peer.peer_id).ok().flatten();
        if let (Some(text), true) = (ticket, peer.claimable) {
            tried = true;
            match desktop_api::claim_peer(
                &identity.base,
                &identity.desktop_token,
                &peer.peer_id,
                Some(text),
            ) {
                Ok(desktop_api::Claim::Claimed { peer_token, .. }) => {
                    if host.save_peer_token(&peer.peer_id, &peer_token).is_ok() {
                        out.claimed.push(peer.peer_id.clone());
                        sealed = Some(peer_token);
                        ticket = None;
                    } else {
                        out.notice = Some("The peer token could not be saved".into());
                    }
                }
                Ok(desktop_api::Claim::Rejected) => {}
                Err(error) => out.notice = Some(error),
            }
        }
        if let Some(token) = sealed {
            tokens.insert(peer.peer_id.clone(), token);
        }
    }
    if tried && out.claimed.is_empty() && out.notice.is_none() {
        out.notice = Some("That ticket is not valid, was already used or has expired".into());
    }
    // A link the server dropped or revoked keeps no sealed token.
    for link in &links.executors {
        let Some(peer_id) = link.peer_id.as_deref() else {
            continue;
        };
        let known = mine.iter().any(|peer| peer.peer_id == peer_id)
            || out.unreadable.iter().any(|id| id == peer_id);
        if !known {
            let _ = host.wipe_peer_token(peer_id);
        }
    }
    out.prep = Some(PrimaryPrep { identity, tokens });
    out
}

/// What applying a sync did to the links, for the app to act on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncChange {
    /// A claim made (or renewed) this link: it is on and its key is pinned.
    Linked(String),
    /// The server revoked this pairing: the link is over until a new pairing.
    Revoked(String),
    /// The server no longer lists this link: it is gone.
    Removed(String),
    /// The server's key for the executor differs from the pinned one: the link is blocked.
    KeyChanged(String),
}

/// Applies a sync to the links. A new pairing is taken only from a claim the owner made by
/// pasting a ticket; a known pair keeps its pin, so a changed key blocks the link instead of
/// being taken silently.
pub fn apply_primary_sync(links: &mut PeerLinks, sync: &PrimarySync) -> Vec<SyncChange> {
    let mut changes = Vec::new();
    for row in &sync.rows {
        if row.state == "revoked" {
            if let Some(link) = links.get_mut(&row.desktop_id) {
                if link.peer_id.as_deref() == Some(row.peer_id.as_str()) {
                    let first = !link.revoked;
                    // Also when a socket already saw the revoke: the pin and snapshot go now.
                    link.end_pairing();
                    if first {
                        changes.push(SyncChange::Revoked(row.desktop_id.clone()));
                    }
                }
            }
            continue;
        }
        let Some(key) = row.executor_key else {
            continue;
        };
        if sync.claimed.contains(&row.peer_id) {
            links.relink(&row.desktop_id, &key, &row.peer_id);
            let link = links.entry(&row.desktop_id);
            link.name = row.name.clone();
            link.enabled = true;
            changes.push(SyncChange::Linked(row.desktop_id.clone()));
            continue;
        }
        let known = links
            .get(&row.desktop_id)
            .is_some_and(|link| link.peer_id.as_deref() == Some(row.peer_id.as_str()));
        if known {
            if let Some(link) = links.get_mut(&row.desktop_id) {
                link.name = row.name.clone();
            }
            if links.observe_key(&row.desktop_id, &key) == KeyCheck::Changed {
                changes.push(SyncChange::KeyChanged(row.desktop_id.clone()));
            }
        }
    }
    if sync.fetched {
        let listed = |peer_id: &str| {
            sync.rows.iter().any(|row| row.peer_id == peer_id)
                || sync.unreadable.iter().any(|id| id == peer_id)
        };
        let gone: Vec<String> = links
            .executors
            .iter()
            .filter(|link| link.peer_id.as_deref().is_some_and(|id| !listed(id)))
            .map(|link| link.desktop_id.clone())
            .collect();
        for desktop in gone {
            links.remove(&desktop);
            changes.push(SyncChange::Removed(desktop));
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_channel_is_always_in_the_peer_range() {
        for _ in 0..1000 {
            assert!(peer_channel() >= PEER_CHANNEL_MIN);
        }
    }

    fn row(peer: &str, desktop: &str, state: &str, key: u8) -> PrimaryRow {
        PrimaryRow {
            peer_id: peer.into(),
            desktop_id: desktop.into(),
            name: "Workstation".into(),
            state: state.into(),
            permission: None,
            executor_key: Some([key; 32]),
        }
    }

    fn sync(rows: Vec<PrimaryRow>, claimed: &[&str]) -> PrimarySync {
        PrimarySync {
            fetched: true,
            rows,
            claimed: claimed.iter().map(|p| p.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_claim_links_a_desktop_and_pins_its_key() {
        let mut links = PeerLinks::default();
        let changes = apply_primary_sync(
            &mut links,
            &sync(vec![row("p1", "e1", "pending", 5)], &["p1"]),
        );
        assert_eq!(changes, vec![SyncChange::Linked("e1".into())]);
        let link = links.get("e1").unwrap();
        assert!(link.enabled && link.peer_id.as_deref() == Some("p1"));
        assert_eq!(link.pinned_key(), Some([5u8; 32]));
        assert_eq!(link.name, "Workstation");
    }

    #[test]
    fn a_row_nobody_claimed_is_not_taken_and_a_changed_key_blocks() {
        let mut links = PeerLinks::default();
        assert!(
            apply_primary_sync(&mut links, &sync(vec![row("p1", "e1", "pending", 5)], &[]))
                .is_empty()
        );
        assert!(links.executors.is_empty());
        apply_primary_sync(
            &mut links,
            &sync(vec![row("p1", "e1", "pending", 5)], &["p1"]),
        );
        let changes = apply_primary_sync(
            &mut links,
            &sync(vec![row("p1", "e1", "confirmed", 9)], &[]),
        );
        assert_eq!(changes, vec![SyncChange::KeyChanged("e1".into())]);
        assert!(links.get("e1").unwrap().key_blocked);
    }

    #[test]
    fn a_revoked_row_ends_the_link_and_a_missing_one_removes_it() {
        let mut links = PeerLinks::default();
        apply_primary_sync(
            &mut links,
            &sync(vec![row("p1", "e1", "pending", 5)], &["p1"]),
        );
        let changes =
            apply_primary_sync(&mut links, &sync(vec![row("p1", "e1", "revoked", 5)], &[]));
        assert_eq!(changes, vec![SyncChange::Revoked("e1".into())]);
        assert!(links.get("e1").unwrap().revoked);
        let changes = apply_primary_sync(&mut links, &sync(vec![], &[]));
        assert_eq!(changes, vec![SyncChange::Removed("e1".into())]);
        assert!(links.executors.is_empty());
    }

    #[test]
    fn an_unreadable_row_is_never_dropped_and_a_failed_fetch_changes_nothing() {
        let mut links = PeerLinks::default();
        apply_primary_sync(
            &mut links,
            &sync(vec![row("p1", "e1", "pending", 5)], &["p1"]),
        );
        let mut unreadable = sync(vec![], &[]);
        unreadable.unreadable = vec!["p1".into()];
        assert!(apply_primary_sync(&mut links, &unreadable).is_empty());
        let mut failed = sync(vec![], &[]);
        failed.fetched = false;
        assert!(apply_primary_sync(&mut links, &failed).is_empty());
        assert!(links.get("e1").is_some());
    }

    #[test]
    fn a_link_revoked_by_a_move_drops_its_pin_and_snapshot_and_a_new_claim_relinks() {
        let mut links = PeerLinks::default();
        apply_primary_sync(
            &mut links,
            &sync(vec![row("p1", "e1", "pending", 5)], &["p1"]),
        );
        links.set_snapshot(
            "e1",
            crate::mobile::peer_wire::ExecutorSnapshot::new(
                7,
                crate::mobile::peer_wire::RosterResult {
                    monos: vec![],
                    ..Default::default()
                },
            ),
        );
        // The executor was moved to another primary: this primary sees its row revoked.
        let changes =
            apply_primary_sync(&mut links, &sync(vec![row("p1", "e1", "revoked", 5)], &[]));
        assert_eq!(changes, vec![SyncChange::Revoked("e1".into())]);
        let link = links.get("e1").unwrap();
        assert!(link.revoked && link.pinned_key().is_none() && link.snapshot.is_none());
        // A repeated sync reports nothing new.
        assert!(
            apply_primary_sync(&mut links, &sync(vec![row("p1", "e1", "revoked", 5)], &[]))
                .is_empty()
        );
        // A socket saw the revoke first: the next sync still drops the pin.
        links.get_mut("e1").unwrap().executor_key = Some("kept".into());
        assert!(
            apply_primary_sync(&mut links, &sync(vec![row("p1", "e1", "revoked", 5)], &[]))
                .is_empty()
        );
        assert!(links.get("e1").unwrap().executor_key.is_none());
        // Moved back: a new pending row (new peer id) is not taken without the owner's ticket.
        assert!(apply_primary_sync(
            &mut links,
            &sync(
                vec![row("p1", "e1", "revoked", 5), row("p2", "e1", "pending", 5)],
                &[]
            )
        )
        .is_empty());
        assert!(links.get("e1").unwrap().revoked);
        // Pasting the new ticket works as the first time.
        let changes = apply_primary_sync(
            &mut links,
            &sync(
                vec![row("p1", "e1", "revoked", 5), row("p2", "e1", "pending", 5)],
                &["p2"],
            ),
        );
        assert_eq!(changes, vec![SyncChange::Linked("e1".into())]);
        let link = links.get("e1").unwrap();
        assert!(!link.revoked && link.enabled);
        assert_eq!(link.peer_id.as_deref(), Some("p2"));
        assert_eq!(link.pinned_key(), Some([5u8; 32]));
    }
}
