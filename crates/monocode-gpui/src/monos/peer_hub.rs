//! The primary desktop's links to its executors, as the Monos manager holds them: the
//! `peer-links` store, one live [`PeerConn`] per executor that is switched on, and the table that
//! matches an answer to the call that asked for it.
//!
//! Nothing here touches a window, a socket or a clock: the link is polled with the time the
//! caller passes in, the connection comes from a [`ConnFactory`] (the relay in the app, a script
//! in a test) and every outcome is returned as a [`HubEvent`] for the manager to apply to its
//! proposals, its settings and its audit.
use monocode_core::mobile::{
    peer_link::{
        LinkState,
        client::{
            CallError, CallId, CallResult, LinkEvent, SendOutcome, offline_outcome, send_outcome,
            start_outcome, status_state,
        },
        live::{self, PeerConn, PrimaryPrep},
        store::{ExecutorLink, PeerLinks},
    },
    peer_wire::{
        self, CommandNotice, CommandSend, CommandStatusRequest, DirectSend, ExecutorSnapshot, Push,
        ReadSessionRequest, RosterResult, StartSend, StatusRequest,
    },
    policy::Permission,
    web_link::attached_host,
};
use monocode_core::mono::chief::ProposalState;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};

/// Opens the live link of one executor. The app's factory dials the relay; a test returns a
/// script.
pub(crate) trait ConnFactory {
    fn open(
        &mut self,
        executor: &ExecutorLink,
        prep: Option<&PrimaryPrep>,
    ) -> Result<Box<dyn PeerConn>, String>;
    /// Whether the link talks to a real socket, so the app polls it on a short timer while a
    /// call is out. A test drives the poll by hand.
    fn live(&self) -> bool {
        true
    }
}

/// The relay.
pub(crate) struct LiveFactory;

impl ConnFactory for LiveFactory {
    fn open(
        &mut self,
        executor: &ExecutorLink,
        prep: Option<&PrimaryPrep>,
    ) -> Result<Box<dyn PeerConn>, String> {
        let host = attached_host().ok_or("The mobile service is not running")?;
        let prep = prep.ok_or("This desktop's identity is not loaded yet")?;
        live::open_link(&host, prep, executor)
    }
}

/// What a call in flight was for.
enum Call {
    Roster,
    Send {
        proposal: String,
    },
    /// A `peer.start` (phase 5).
    Start {
        proposal: String,
    },
    /// A `peer.direct.send` (phase 6).
    Direct {
        proposal: String,
    },
    Status {
        proposal: String,
    },
    Read {
        op: u64,
    },
    ReadSession {
        op: u64,
    },
}

/// The most sessions whose busy flag is remembered per executor.
const BUSY_MAX: usize = 512;

/// What the hub reports after a poll or a call.
#[derive(Debug, PartialEq)]
pub(crate) enum HubEvent {
    /// The state of a link changed.
    State {
        desktop: String,
        state: LinkState,
        reason: Option<String>,
    },
    /// The stored links changed (a new snapshot, a revoke): save them.
    Changed,
    /// The answer to a `peer.command.send` of this proposal.
    Sent {
        desktop: String,
        proposal: String,
        outcome: SendOutcome,
    },
    /// The answer to a `peer.start` of this proposal (phase 5): the outcome and, for an accepted
    /// start, the id of the Mono it went through.
    StartSent {
        desktop: String,
        proposal: String,
        outcome: SendOutcome,
        mono_id: Option<String>,
    },
    /// The answer to a `peer.direct.send` of this proposal (phase 6).
    DirectSent {
        desktop: String,
        proposal: String,
        outcome: SendOutcome,
    },
    /// The answer to a `peer.command.status` of this proposal; `None` is an unusable answer.
    Resolved {
        desktop: String,
        proposal: String,
        state: Option<ProposalState>,
    },
    /// The answer to a `peer.status` read.
    Read {
        desktop: String,
        op: u64,
        result: CallResult,
    },
    /// The answer to a `peer.readSession` read.
    SessionRead {
        desktop: String,
        op: u64,
        result: CallResult,
    },
    /// A delivery notice the executor pushed. Best effort: the app applies it to the matching
    /// proposal only when that is still waiting and belongs to this executor.
    Notice {
        desktop: String,
        notice: CommandNotice,
    },
}

struct Entry {
    conn: Box<dyn PeerConn>,
    /// The pairing this link was opened for.
    peer_id: String,
}

pub(crate) struct PeerHub {
    pub(crate) links: PeerLinks,
    factory: Box<dyn ConnFactory>,
    prep: Option<PrimaryPrep>,
    conns: HashMap<String, Entry>,
    calls: HashMap<(String, CallId), Call>,
    states: HashMap<String, (LinkState, Option<String>)>,
    seen: HashMap<String, u64>,
    /// Links whose roster was answered during the current connection (cleared when the link
    /// leaves `Connected`). A roster kept from before, or from a stored snapshot, never counts.
    roster_fresh: std::collections::HashSet<String>,
    /// Why a link could not be opened, by executor.
    open_errors: HashMap<String, String>,
    /// The last `peer.status` answer of each executor with the time it came.
    pub(crate) last_status: HashMap<String, (u64, peer_wire::StatusResult)>,
    /// What each executor last pushed about a session: (busy, when it came). Memory only; a hint
    /// that is shown with its age, never the truth.
    busy: HashMap<String, HashMap<i64, (bool, u64)>>,
}

impl PeerHub {
    pub(crate) fn new(links: PeerLinks, factory: Box<dyn ConnFactory>) -> Self {
        Self {
            links,
            factory,
            prep: None,
            conns: HashMap::new(),
            calls: HashMap::new(),
            states: HashMap::new(),
            seen: HashMap::new(),
            roster_fresh: std::collections::HashSet::new(),
            open_errors: HashMap::new(),
            last_status: HashMap::new(),
            busy: HashMap::new(),
        }
    }

    pub(crate) fn set_prep(&mut self, prep: Option<PrimaryPrep>) {
        self.prep = prep;
    }

    pub(crate) fn live(&self) -> bool {
        self.factory.live()
    }

    // ---- What the Chief and Settings read ----

    /// The state of the link to `desktop` and why, as the owner reads it.
    pub(crate) fn state_of(&self, desktop: &str) -> (LinkState, Option<String>) {
        let Some(link) = self.links.get(desktop) else {
            return (LinkState::Off, None);
        };
        if link.revoked {
            return (
                LinkState::Revoked,
                Some("The pairing was revoked; link the desktop again".into()),
            );
        }
        if link.key_blocked {
            return (
                LinkState::Revoked,
                Some("The other desktop's key changed; link it again to trust it".into()),
            );
        }
        if let Some(state) = self.states.get(desktop) {
            return state.clone();
        }
        (
            LinkState::Off,
            self.open_errors
                .get(desktop)
                .cloned()
                .or_else(|| (!link.enabled).then(|| "The link is switched off".to_owned())),
        )
    }

    pub(crate) fn is_connected(&self, desktop: &str) -> bool {
        self.state_of(desktop).0 == LinkState::Connected
    }

    /// The permission the executor gave this primary, while the link is up.
    pub(crate) fn permission_of(&self, desktop: &str) -> Option<Permission> {
        self.conns.get(desktop).and_then(|e| e.conn.permission())
    }

    /// Whether `peer.readSession` is allowed on the link to `desktop` right now: connected, and
    /// the executor's last `confirmed` state carried `readSessions`.
    pub(crate) fn can_read_sessions(&self, desktop: &str) -> bool {
        self.is_connected(desktop)
            && self
                .conns
                .get(desktop)
                .is_some_and(|e| e.conn.can_read_sessions())
    }

    /// Every pushed busy flag of `desktop`, by session.
    pub(crate) fn pushed_busy_all(&self, desktop: &str) -> Vec<(i64, bool, u64)> {
        let mut all: Vec<(i64, bool, u64)> = self
            .busy
            .get(desktop)
            .map(|map| {
                map.iter()
                    .map(|(id, (busy, at))| (*id, *busy, *at))
                    .collect()
            })
            .unwrap_or_default();
        all.sort_by_key(|(id, _, _)| *id);
        all
    }

    /// Whether `session` is one this executor told us about: a session of a Mono of its last
    /// roster, or a row of its last `peer.status`. A push about anything else is ignored.
    fn knows_session(&self, desktop: &str, session: i64) -> bool {
        let in_roster = self
            .links
            .get(desktop)
            .and_then(|link| link.snapshot.as_ref())
            .is_some_and(|s| s.monos.iter().any(|m| m.session_ids.contains(&session)));
        in_roster
            || self
                .last_status
                .get(desktop)
                .is_some_and(|(_, rows)| rows.rows.iter().any(|row| row.session_id == session))
    }

    /// Whether the roster of `desktop` was answered during the current connection.
    pub(crate) fn roster_is_fresh(&self, desktop: &str) -> bool {
        self.is_connected(desktop) && self.roster_fresh.contains(desktop)
    }

    /// When the executor was last connected (or answered), in the caller's clock.
    pub(crate) fn last_seen(&self, desktop: &str) -> Option<u64> {
        self.seen.get(desktop).copied().or_else(|| {
            self.links
                .get(desktop)
                .and_then(|l| l.snapshot.as_ref())
                .map(|s| s.taken_at)
        })
    }

    /// Whether anything waits for the link on a short timer: a call out, or a handshake.
    pub(crate) fn needs_fast_poll(&self) -> bool {
        !self.calls.is_empty()
            || self.conns.values().any(|entry| {
                matches!(
                    entry.conn.state(),
                    LinkState::Connecting | LinkState::Pending
                )
            })
    }

    pub(crate) fn has_conns(&self) -> bool {
        !self.conns.is_empty()
    }

    // ---- Starting and stopping links ----

    /// Makes the live links match the stored ones: opens and starts what is switched on and
    /// usable, stops and drops what is not.
    pub(crate) fn reconcile(&mut self, now: u64) -> Vec<HubEvent> {
        let mut out = Vec::new();
        let wanted: Vec<ExecutorLink> = self
            .links
            .executors
            .iter()
            .filter(|l| l.enabled && !l.revoked && !l.key_blocked && l.peer_id.is_some())
            .cloned()
            .collect();
        // A link whose desktop is gone or off, or that was opened for another pairing, is stopped.
        let stale: Vec<String> = self
            .conns
            .iter()
            .filter(|(id, entry)| {
                !wanted.iter().any(|l| {
                    &l.desktop_id == *id && l.peer_id.as_deref() == Some(entry.peer_id.as_str())
                })
            })
            .map(|(id, _)| id.clone())
            .collect();
        for desktop in stale {
            self.stop(&desktop, now, &mut out);
        }
        for link in wanted {
            if self.conns.contains_key(&link.desktop_id) {
                continue;
            }
            match self.factory.open(&link, self.prep.as_ref()) {
                Ok(conn) => {
                    self.open_errors.remove(&link.desktop_id);
                    self.conns.insert(
                        link.desktop_id.clone(),
                        Entry {
                            conn,
                            peer_id: link.peer_id.clone().unwrap_or_default(),
                        },
                    );
                    let events = self
                        .conns
                        .get_mut(&link.desktop_id)
                        .map(|e| e.conn.start(now))
                        .unwrap_or_default();
                    self.absorb(&link.desktop_id, events, now, &mut out);
                }
                Err(error) => {
                    self.open_errors.insert(link.desktop_id.clone(), error);
                }
            }
        }
        out
    }

    /// Stops the link of `desktop` and forgets its live state.
    fn stop(&mut self, desktop: &str, now: u64, out: &mut Vec<HubEvent>) {
        if let Some(mut entry) = self.conns.remove(desktop) {
            let events = entry.conn.stop();
            // The calls in flight end `Lost` before the link goes.
            self.conns.insert(desktop.to_owned(), entry);
            self.absorb(desktop, events, now, out);
            self.conns.remove(desktop);
        }
        self.calls.retain(|(id, _), _| id != desktop);
        self.states.remove(desktop);
        // A pushed flag says nothing once the link is gone.
        self.busy.remove(desktop);
        self.roster_fresh.remove(desktop);
    }

    /// Removes a link for good (Unlink): stops it and drops its stored entry.
    pub(crate) fn unlink(&mut self, desktop: &str, now: u64) -> Vec<HubEvent> {
        let mut out = Vec::new();
        self.stop(desktop, now, &mut out);
        self.links.remove(desktop);
        self.seen.remove(desktop);
        self.last_status.remove(desktop);
        self.busy.remove(desktop);
        self.open_errors.remove(desktop);
        out.push(HubEvent::Changed);
        out
    }

    // ---- Driving the links ----

    /// Reads what every link has and runs its timers.
    pub(crate) fn poll(&mut self, now: u64) -> Vec<HubEvent> {
        let mut out = Vec::new();
        let ids: Vec<String> = self.conns.keys().cloned().collect();
        for id in ids {
            let events = match self.conns.get_mut(&id) {
                Some(entry) => entry.conn.poll(now),
                None => continue,
            };
            self.absorb(&id, events, now, &mut out);
            if self.is_connected(&id) {
                self.seen.insert(id, now);
            }
        }
        out
    }

    fn absorb(&mut self, desktop: &str, events: Vec<LinkEvent>, now: u64, out: &mut Vec<HubEvent>) {
        let mut queue: VecDeque<LinkEvent> = events.into();
        while let Some(event) = queue.pop_front() {
            match event {
                LinkEvent::State(state, reason) => {
                    let was_connected = self
                        .states
                        .get(desktop)
                        .is_some_and(|(before, _)| *before == LinkState::Connected);
                    if state != LinkState::Connected || !was_connected {
                        self.roster_fresh.remove(desktop);
                    }
                    self.states
                        .insert(desktop.to_owned(), (state, reason.clone()));
                    if state == LinkState::Connected {
                        self.seen.insert(desktop.to_owned(), now);
                    } else {
                        // A flag pushed on an earlier connection is not shown as current.
                        self.busy.remove(desktop);
                    }
                    if state == LinkState::Revoked
                        && let Some(link) = self.links.get_mut(desktop)
                    {
                        link.revoked = true;
                        out.push(HubEvent::Changed);
                    }
                    out.push(HubEvent::State {
                        desktop: desktop.to_owned(),
                        state,
                        reason,
                    });
                    if state == LinkState::Connected
                        && let Ok(more) =
                            self.request(desktop, peer_wire::ROSTER, json!({}), Call::Roster, now)
                    {
                        queue.extend(more);
                    }
                }
                LinkEvent::Permission(_) | LinkEvent::Capabilities(_) => {}
                LinkEvent::Push(push) => match push {
                    Push::Status(status) => {
                        if self.knows_session(desktop, status.session_id) {
                            let map = self.busy.entry(desktop.to_owned()).or_default();
                            if map.len() >= BUSY_MAX
                                && !map.contains_key(&status.session_id)
                                && let Some(oldest) =
                                    map.iter().min_by_key(|(_, (_, at))| *at).map(|(id, _)| *id)
                            {
                                map.remove(&oldest);
                            }
                            map.insert(status.session_id, (status.busy, now));
                        }
                    }
                    Push::Notice(notice) => out.push(HubEvent::Notice {
                        desktop: desktop.to_owned(),
                        notice,
                    }),
                },
                LinkEvent::Answer { id, result } => {
                    let Some(call) = self.calls.remove(&(desktop.to_owned(), id)) else {
                        continue;
                    };
                    match call {
                        Call::Roster => {
                            let roster = match &result {
                                CallResult::Ok(value) => {
                                    serde_json::from_value::<RosterResult>(value.clone()).ok()
                                }
                                _ => None,
                            };
                            if let Some(roster) = roster {
                                self.roster_fresh.insert(desktop.to_owned());
                                self.links
                                    .set_snapshot(desktop, ExecutorSnapshot::new(now, roster));
                                out.push(HubEvent::Changed);
                            }
                        }
                        Call::Send { proposal } => out.push(HubEvent::Sent {
                            desktop: desktop.to_owned(),
                            proposal,
                            outcome: send_outcome(&result),
                        }),
                        Call::Start { proposal } => {
                            let (outcome, mono_id) = start_outcome(&result);
                            out.push(HubEvent::StartSent {
                                desktop: desktop.to_owned(),
                                proposal,
                                outcome,
                                mono_id,
                            });
                        }
                        Call::Direct { proposal } => out.push(HubEvent::DirectSent {
                            desktop: desktop.to_owned(),
                            proposal,
                            outcome: send_outcome(&result),
                        }),
                        Call::Status { proposal } => out.push(HubEvent::Resolved {
                            desktop: desktop.to_owned(),
                            proposal,
                            state: status_state(&result),
                        }),
                        Call::ReadSession { op } => out.push(HubEvent::SessionRead {
                            desktop: desktop.to_owned(),
                            op,
                            result,
                        }),
                        Call::Read { op } => {
                            if let CallResult::Ok(value) = &result
                                && let Ok(rows) =
                                    serde_json::from_value::<peer_wire::StatusResult>(value.clone())
                            {
                                self.last_status
                                    .insert(desktop.to_owned(), (now, rows.bounded()));
                            }
                            out.push(HubEvent::Read {
                                desktop: desktop.to_owned(),
                                op,
                                result,
                            });
                        }
                    }
                }
            }
        }
    }

    /// Writes one call. The answer arrives through [`PeerHub::poll`] as a [`HubEvent`].
    fn request(
        &mut self,
        desktop: &str,
        method: &str,
        params: Value,
        what: Call,
        now: u64,
    ) -> Result<Vec<LinkEvent>, CallError> {
        let entry = self
            .conns
            .get_mut(desktop)
            .ok_or(CallError::Offline(LinkState::Off))?;
        let (id, events) = entry.conn.call(method, params, now)?;
        self.calls.insert((desktop.to_owned(), id), what);
        Ok(events)
    }

    fn requested(
        &mut self,
        desktop: &str,
        method: &str,
        params: Value,
        what: Call,
        now: u64,
    ) -> Result<Vec<HubEvent>, CallError> {
        let mut out = Vec::new();
        let events = self.request(desktop, method, params, what, now)?;
        self.absorb(desktop, events, now, &mut out);
        Ok(out)
    }

    /// Sends the owner's confirmed command. `Err` means nothing was written: the link is not
    /// `Connected` (`refused("offline")`) or the request does not fit.
    pub(crate) fn send_command(
        &mut self,
        desktop: &str,
        send: &CommandSend,
        now: u64,
    ) -> Result<Vec<HubEvent>, SendOutcome> {
        let params =
            serde_json::to_value(send).map_err(|_| SendOutcome::Refused("invalid".to_owned()))?;
        self.requested(
            desktop,
            peer_wire::COMMAND_SEND,
            params,
            Call::Send {
                proposal: send.proposal_id.clone(),
            },
            now,
        )
        .map_err(|error| match error {
            CallError::Offline(_) => offline_outcome(),
            CallError::TooLarge => SendOutcome::Refused("invalid".to_owned()),
        })
    }

    /// Sends the owner's confirmed start (phase 5). Same semantics as [`PeerHub::send_command`]:
    /// `Err` means nothing was written (the link is not `Connected`, or the request does not
    /// fit); a lost answer is resolved later with `peer.command.status`, never by sending again.
    pub(crate) fn send_start(
        &mut self,
        desktop: &str,
        send: &StartSend,
        now: u64,
    ) -> Result<Vec<HubEvent>, SendOutcome> {
        let params =
            serde_json::to_value(send).map_err(|_| SendOutcome::Refused("invalid".to_owned()))?;
        self.requested(
            desktop,
            peer_wire::START,
            params,
            Call::Start {
                proposal: send.proposal_id.clone(),
            },
            now,
        )
        .map_err(|error| match error {
            CallError::Offline(_) => offline_outcome(),
            CallError::TooLarge => SendOutcome::Refused("invalid".to_owned()),
        })
    }

    /// Sends the owner's confirmed direct send (phase 6). Same semantics as
    /// [`PeerHub::send_command`]: `Err` means nothing was written (the link is not `Connected`, or
    /// the request does not fit); a lost answer is resolved later with `peer.command.status`,
    /// never by sending again.
    pub(crate) fn send_direct(
        &mut self,
        desktop: &str,
        send: &DirectSend,
        now: u64,
    ) -> Result<Vec<HubEvent>, SendOutcome> {
        let params =
            serde_json::to_value(send).map_err(|_| SendOutcome::Refused("invalid".to_owned()))?;
        self.requested(
            desktop,
            peer_wire::DIRECT_SEND,
            params,
            Call::Direct {
                proposal: send.proposal_id.clone(),
            },
            now,
        )
        .map_err(|error| match error {
            CallError::Offline(_) => offline_outcome(),
            CallError::TooLarge => SendOutcome::Refused("invalid".to_owned()),
        })
    }

    /// Asks the executor what became of `proposal` (never sends it again).
    pub(crate) fn ask_status(
        &mut self,
        desktop: &str,
        proposal: &str,
        now: u64,
    ) -> Result<Vec<HubEvent>, CallError> {
        let params = serde_json::to_value(CommandStatusRequest {
            proposal_id: proposal.to_owned(),
        })
        .unwrap_or(Value::Null);
        self.requested(
            desktop,
            peer_wire::COMMAND_STATUS,
            params,
            Call::Status {
                proposal: proposal.to_owned(),
            },
            now,
        )
    }

    /// Asks for the executor's roster again (on connect, and on demand).
    pub(crate) fn refresh_roster(&mut self, desktop: &str, now: u64) -> Vec<HubEvent> {
        self.requested(desktop, peer_wire::ROSTER, json!({}), Call::Roster, now)
            .unwrap_or_default()
    }

    /// Asks for the executor's session rows for read number `op`.
    pub(crate) fn read_status(
        &mut self,
        desktop: &str,
        request: &StatusRequest,
        op: u64,
        now: u64,
    ) -> Result<Vec<HubEvent>, CallError> {
        let params = serde_json::to_value(request).unwrap_or(Value::Null);
        self.requested(desktop, peer_wire::STATUS, params, Call::Read { op }, now)
    }

    /// Asks the executor for the last exchanges of `session` for read number `op`.
    pub(crate) fn read_session(
        &mut self,
        desktop: &str,
        session: i64,
        op: u64,
        now: u64,
    ) -> Result<Vec<HubEvent>, CallError> {
        let params = serde_json::to_value(ReadSessionRequest {
            session_id: session,
        })
        .unwrap_or(Value::Null);
        self.requested(
            desktop,
            peer_wire::READ_SESSION,
            params,
            Call::ReadSession { op },
            now,
        )
    }

    /// Whether a roster call of `desktop` is already out.
    pub(crate) fn roster_pending(&self, desktop: &str) -> bool {
        self.calls
            .iter()
            .any(|((d, _), call)| d == desktop && matches!(call, Call::Roster))
    }

    /// The calls of `proposal`'s kind in flight, so a status is not asked twice at once.
    pub(crate) fn status_pending(&self, desktop: &str, proposal: &str) -> bool {
        self.calls.iter().any(|((d, _), call)| {
            d == desktop && matches!(call, Call::Status { proposal: p } if p == proposal)
        })
    }
}
