//! The primary side of the desktop peers feature in the Monos manager: the links to the
//! owner's other desktops (the executors), what the Chief may read and propose through them,
//! the owner's Send for a command through a Mono of another desktop, and the list Settings shows.
//!
//! The decisions are the core's (`mobile::peer_link`, `mono::chief`); [`PeerHub`] holds the live
//! links. This file applies what the hub reports: a proposal's state follows the executor's
//! answers, a lost answer becomes `Unknown` and is asked again with `peer.command.status` (the
//! command is never sent twice), and every remote read and command is audited.
use super::{
    Monos,
    chief_commands::Routing,
    peer_hub::{ConnFactory, HubEvent, LiveFactory, PeerHub},
    peer_overview::{self, DesktopFact, Filters, Reading, clean_line, machine_label},
};
use crate::runtime::{Database, locked};
use gpui::Context;
use monocode_core::mobile::{
    audit::{self, Lifecycle, PeerEvent, PeerRecord, Transport},
    peer_link::{
        LinkState,
        client::{CallResult, SendOutcome},
        live::{PrimarySync, SyncChange, apply_primary_sync, sync_primary},
        store::PeerLinks,
    },
    peer_wire::{
        CommandSend, CreateMono, DirectSend, ExecutorSnapshot, MONO_NAME_MAX, Refusal, StartSend,
        StatusRequest, StatusResult,
    },
    policy::Permission,
    web_link::{attached_host, noise},
};
use monocode_core::mono::{
    self,
    chief::{self, Owners, Proposal, ProposalState, Route, Surface},
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// How often the app asks the web server about its links again.
const SYNC_EVERY_MS: u64 = 5 * 60_000;
/// A roster snapshot older than this is asked for again when the Chief reads or proposes.
const ROSTER_MAX_AGE_MS: u64 = 30_000;
/// The last `peer.status` rows of a desktop count for a direct send only this long: a session
/// that was unowned long ago may have an owner now. The executor decides again either way.
const STATUS_MAX_AGE_MS: u64 = 10 * 60_000;
/// How often a command that waits at an executor is asked about.
const ASK_EVERY_MS: u64 = 10_000;
/// How often the links are polled while a call is out or a handshake runs.
const PUMP_EVERY: Duration = Duration::from_millis(250);

/// One `chief.overview` of other desktops, waiting for its machines to answer.
struct ReadOp {
    call: mono::bridge::Call,
    desktops: Vec<String>,
    waiting: HashSet<String>,
    live: HashMap<String, StatusResult>,
    missed: HashMap<String, &'static str>,
    status: Option<String>,
    query: Option<String>,
    mono: Option<String>,
    limit: usize,
}

/// The primary's state in the manager.
pub(crate) struct PeerPrimary {
    pub(super) hub: PeerHub,
    ops: HashMap<u64, ReadOp>,
    next_op: u64,
    syncing: bool,
    pumping: bool,
    /// What the last link attempt or sync told the owner, for Settings.
    pub(crate) notice: Option<String>,
    /// A fixed clock, set by a test; the wall clock otherwise.
    pub(crate) clock: Option<u64>,
    /// When each waiting command was last asked about.
    asked: HashMap<String, u64>,
    /// The state each link was last audited in.
    audited: HashMap<String, LinkState>,
    last_sync: u64,
}

impl PeerPrimary {
    pub(super) fn load(store: &Database) -> Self {
        let links = locked(store)
            .ok()
            .and_then(|db| PeerLinks::load(&db).ok())
            .unwrap_or_default();
        Self::with(links, Box::new(LiveFactory))
    }

    pub(super) fn with(links: PeerLinks, factory: Box<dyn ConnFactory>) -> Self {
        Self {
            hub: PeerHub::new(links, factory),
            ops: HashMap::new(),
            next_op: 1,
            syncing: false,
            pumping: false,
            notice: None,
            clock: None,
            asked: HashMap::new(),
            audited: HashMap::new(),
            last_sync: 0,
        }
    }
}

/// One linked desktop as Settings lists it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DesktopRow {
    pub id: String,
    pub name: String,
    pub state: LinkState,
    pub reason: Option<String>,
    /// When the desktop was last connected, in the app's clock.
    pub last_seen: Option<u64>,
    pub permission: Option<Permission>,
}

fn refusal_of(text: &str) -> Option<Refusal> {
    [
        Refusal::Offline,
        Refusal::Rate,
        Refusal::Clock,
        Refusal::Revoked,
        Refusal::Disabled,
        Refusal::NotAccepting,
        Refusal::ReadOnly,
        Refusal::NotSelected,
        Refusal::UnknownMono,
        Refusal::UnknownSession,
        Refusal::Invalid,
        Refusal::Unavailable,
        Refusal::StartsOff,
        Refusal::CreateOff,
        Refusal::MonoCap,
        Refusal::UnknownProject,
        Refusal::DirectOff,
        Refusal::Owned,
    ]
    .into_iter()
    .find(|r| r.as_str() == text)
}

impl Monos {
    // ---- Clock, storage and start ----

    /// The clock of the links and of `createdAt`: the wall clock, or the one a test fixed.
    pub(crate) fn peer_now(&self) -> u64 {
        self.peer.clock.unwrap_or_else(monocode_core::time::now_ms)
    }

    fn peer_save(&mut self) {
        let saved = locked(&self.store).and_then(|db| self.peer.hub.links.save(&db));
        if let Err(error) = saved {
            self.error = Some(format!("Could not save the linked desktops: {error}"));
        }
    }

    /// Run once the manager exists: reads the web server's rows and starts the links, when any
    /// desktop is linked.
    pub(super) fn peer_start(&mut self, cx: &mut Context<Self>) {
        if !self.peer.hub.links.executors.is_empty() {
            self.peer_sync(None, cx);
        }
    }

    // ---- The grant sync of the primary ----

    /// Reads the rows of this primary from the web server (and claims `ticket`, when the owner
    /// pasted one), off the UI thread, then applies them.
    pub(crate) fn peer_sync(&mut self, ticket: Option<String>, cx: &mut Context<Self>) {
        if self.peer.syncing {
            if ticket.is_some() {
                self.peer.notice = Some("A sync is running; try again in a moment".into());
                cx.notify();
            }
            return;
        }
        let Some(host) = attached_host() else {
            if ticket.is_some() {
                self.peer.notice = Some("The mobile service is not running".into());
                cx.notify();
            }
            return;
        };
        self.peer.syncing = true;
        self.peer.last_sync = self.peer_now();
        let links = self.peer.hub.links.clone();
        let work = cx
            .background_executor()
            .spawn(async move { sync_primary(&host, &links, ticket.as_deref()) });
        cx.spawn(async move |this, cx| {
            let sync = work.await;
            let _ = this.update(cx, |this, cx| {
                this.peer.syncing = false;
                this.peer_apply_sync(sync, cx);
            });
        })
        .detach();
    }

    /// The owner pasted a claim ticket (Settings > Chief > Desktops > Link a desktop).
    pub(crate) fn peer_link_ticket(&mut self, ticket: &str, cx: &mut Context<Self>) {
        let ticket = ticket.trim();
        if ticket.is_empty() || ticket.chars().count() > 256 || ticket.contains(char::is_whitespace)
        {
            self.peer.notice = Some("Paste the claim ticket the web app showed".into());
            cx.notify();
            return;
        }
        self.peer.notice = Some("Linking...".into());
        cx.notify();
        self.peer_sync(Some(ticket.to_owned()), cx);
    }

    /// Applies one sync: new pairings from a claim, revokes, removed links, a changed key. The
    /// links then follow the stored state.
    pub(crate) fn peer_apply_sync(&mut self, mut sync: PrimarySync, cx: &mut Context<Self>) {
        if let Some(prep) = sync.prep.take() {
            self.peer.hub.set_prep(Some(prep));
        }
        let changes = apply_primary_sync(&mut self.peer.hub.links, &sync);
        let linked = changes.iter().find_map(|change| match change {
            SyncChange::Linked(desktop) => Some(desktop.clone()),
            _ => None,
        });
        self.peer.notice = match linked {
            Some(desktop) => {
                let name = self
                    .peer
                    .hub
                    .links
                    .get(&desktop)
                    .map_or_else(String::new, |l| machine_label(&l.name));
                Some(format!(
                    "Linked {name}. Confirm this desktop in {name}'s Settings > Connections > Desktop peers, comparing the fingerprints, before the link works."
                ))
            }
            None => sync.notice.clone().or_else(|| {
                (!changes.is_empty()).then(|| "The linked desktops were updated".to_owned())
            }),
        };
        for change in &changes {
            let (desktop, detail) = match change {
                SyncChange::Linked(d) => (d, "linked"),
                SyncChange::Revoked(d) => (d, "revoked by the server"),
                SyncChange::Removed(d) => (d, "no longer listed by the server"),
                SyncChange::KeyChanged(d) => (d, "the other desktop's key changed"),
            };
            self.peer_audit_lifecycle(desktop, Lifecycle::Revoke, detail, change);
        }
        let now = self.peer_now();
        let events = self.peer.hub.reconcile(now);
        self.peer_save();
        self.peer_apply_events(events, cx);
        cx.notify();
    }

    fn peer_audit_lifecycle(
        &self,
        desktop: &str,
        kind: Lifecycle,
        detail: &str,
        change: &SyncChange,
    ) {
        // A new link is a confirmation of the owner's own click, not a revoke.
        let kind = if matches!(change, SyncChange::Linked(_)) {
            Lifecycle::Enroll
        } else {
            kind
        };
        let (peer_id, fingerprint) = self.peer_ids(desktop);
        audit::record_lifecycle(kind, &peer_id, &fingerprint, Transport::Peer, Some(detail));
    }

    /// The peer id of the link to `desktop` and the fingerprint of its pinned key, for audit.
    fn peer_ids(&self, desktop: &str) -> (String, String) {
        self.peer
            .hub
            .links
            .get(desktop)
            .map(|link| {
                (
                    link.peer_id.clone().unwrap_or_else(|| desktop.to_owned()),
                    link.pinned_key()
                        .map(|key| noise::fingerprint(&key))
                        .unwrap_or_default(),
                )
            })
            .unwrap_or_else(|| (desktop.to_owned(), String::new()))
    }

    // ---- Driving the links ----

    /// Reads what the links have, with the time `now`. The app calls it from its tick and from a
    /// short timer while a call is out; a test calls it with a fixed time.
    pub(crate) fn peer_poll(&mut self, now: u64, cx: &mut Context<Self>) {
        let events = self.peer.hub.poll(now);
        self.peer_apply_events(events, cx);
    }

    /// The manager's tick: poll, ask about commands that wait at an executor, and read the web
    /// server's rows again now and then.
    pub(super) fn peer_tick(&mut self, now: u64, cx: &mut Context<Self>) {
        if self.peer.hub.links.executors.is_empty() && !self.peer.hub.has_conns() {
            return;
        }
        self.peer_poll(now, cx);
        // Links the store switched on or off, or that ended for good, since the last tick.
        let events = self.peer.hub.reconcile(now);
        self.peer_apply_events(events, cx);
        let connected: Vec<String> = self
            .peer
            .hub
            .links
            .executors
            .iter()
            .filter(|l| self.peer.hub.is_connected(&l.desktop_id))
            .map(|l| l.desktop_id.clone())
            .collect();
        for desktop in connected {
            self.peer_resolve(&desktop, now, false, cx);
        }
        if self.peer.hub.live() && now.saturating_sub(self.peer.last_sync) >= SYNC_EVERY_MS {
            self.peer_sync(None, cx);
        }
    }

    /// Keeps the links polled on a short timer while a call is out or a handshake runs, then
    /// hands them back to the tick. Never a busy loop: it sleeps between polls and ends when
    /// nothing waits.
    fn peer_pump(&mut self, cx: &mut Context<Self>) {
        if self.peer.pumping || !self.peer.hub.live() || !self.peer.hub.needs_fast_poll() {
            return;
        }
        self.peer.pumping = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PUMP_EVERY).await;
                let keep = this.update(cx, |this, cx| {
                    let now = this.peer_now();
                    this.peer_poll(now, cx);
                    let keep = this.peer.hub.needs_fast_poll();
                    if !keep {
                        this.peer.pumping = false;
                    }
                    keep
                });
                if !keep.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Asks `desktop` about the commands that wait there, each at most every [`ASK_EVERY_MS`]
    /// (a lost answer, `Unknown`, included). `fresh_link` is a link that just came up: every
    /// waiting command is asked at once. A command is never sent again.
    fn peer_resolve(&mut self, desktop: &str, now: u64, fresh_link: bool, cx: &mut Context<Self>) {
        let waiting: Vec<String> = self
            .chief_proposals()
            .iter()
            .filter(|p| p.route.remote_desktop() == Some(desktop))
            .filter(|p| {
                matches!(
                    p.state,
                    ProposalState::Unknown
                        | ProposalState::QueuedAtMono
                        | ProposalState::QueuedInSession
                )
            })
            .map(|p| p.id.clone())
            .collect();
        for id in waiting {
            let recent = self
                .peer
                .asked
                .get(&id)
                .is_some_and(|at| now.saturating_sub(*at) < ASK_EVERY_MS);
            if self.peer.hub.status_pending(desktop, &id) || (recent && !fresh_link) {
                continue;
            }
            self.peer.asked.insert(id.clone(), now);
            if let Ok(events) = self.peer.hub.ask_status(desktop, &id, now) {
                self.peer_apply_events(events, cx);
            }
        }
    }

    pub(super) fn peer_apply_events(&mut self, events: Vec<HubEvent>, cx: &mut Context<Self>) {
        let mut save = false;
        let mut shown = false;
        for event in events {
            match event {
                HubEvent::Changed => {
                    save = true;
                    shown = true;
                }
                HubEvent::State {
                    desktop,
                    state,
                    reason,
                } => {
                    self.peer_audit_state(&desktop, state, reason.as_deref());
                    shown = true;
                    if state == LinkState::Connected {
                        let now = self.peer_now();
                        self.peer_resolve(&desktop, now, true, cx);
                    }
                }
                HubEvent::Sent {
                    desktop,
                    proposal,
                    outcome,
                } => self.peer_sent(&desktop, &proposal, outcome, cx),
                HubEvent::StartSent {
                    desktop,
                    proposal,
                    outcome,
                    mono_id,
                } => self.peer_start_sent(&desktop, &proposal, outcome, mono_id, cx),
                HubEvent::DirectSent {
                    desktop,
                    proposal,
                    outcome,
                } => self.peer_direct_sent(&desktop, &proposal, outcome, cx),
                HubEvent::Resolved {
                    proposal, state, ..
                } => {
                    if let Some(next) = state {
                        let _ = self.chief_commit(
                            &proposal,
                            |p| {
                                if p.state == next {
                                    Ok(())
                                } else {
                                    p.apply_peer_state(next)
                                }
                            },
                            cx,
                        );
                    }
                }
                HubEvent::Read {
                    desktop,
                    op,
                    result,
                } => self.peer_read_done(&desktop, op, result, cx),
            }
        }
        if save {
            self.peer_save();
        }
        if shown {
            cx.notify();
        }
        self.peer_pump(cx);
    }

    fn peer_audit_state(&mut self, desktop: &str, state: LinkState, reason: Option<&str>) {
        let before = self.peer.audited.insert(desktop.to_owned(), state);
        let (peer_id, fingerprint) = self.peer_ids(desktop);
        let kind = match state {
            LinkState::Connected => Some(Lifecycle::Connect),
            LinkState::Revoked => Some(Lifecycle::Revoke),
            LinkState::Pending => Some(Lifecycle::Pending),
            LinkState::Offline | LinkState::Off if before == Some(LinkState::Connected) => {
                Some(Lifecycle::Disconnect)
            }
            _ => None,
        };
        if let Some(kind) = kind {
            audit::record_lifecycle(kind, &peer_id, &fingerprint, Transport::Peer, reason);
        }
    }

    fn peer_audit_command(
        &self,
        desktop: &str,
        proposal: &str,
        event: PeerEvent,
        reason: Option<Refusal>,
    ) {
        let (peer_id, fingerprint) = self.peer_ids(desktop);
        let mono = self
            .find_proposal(proposal)
            .and_then(|p| match &p.route {
                // A direct send has no Mono: the reserved route id is not an id to log.
                Route::ViaMono { mono_id, .. } if !chief::is_reserved_mono_id(mono_id) => {
                    Some(mono_id.clone())
                }
                Route::ViaMono { .. } | Route::Direct => None,
            })
            .unwrap_or_default();
        audit::record_peer_event(&PeerRecord {
            event,
            peer_id: &peer_id,
            fingerprint: &fingerprint,
            proposal_id: Some(proposal),
            remote_id: Some(proposal),
            mono_id: Some(&mono),
            reason,
            count: None,
        });
    }

    /// The executor answered `peer.command.send`, or no answer came.
    fn peer_sent(
        &mut self,
        desktop: &str,
        proposal: &str,
        outcome: SendOutcome,
        cx: &mut Context<Self>,
    ) {
        match &outcome {
            SendOutcome::Accepted => {
                self.peer_audit_command(desktop, proposal, PeerEvent::CommandAccepted, None)
            }
            SendOutcome::Refused(reason) => self.peer_audit_command(
                desktop,
                proposal,
                PeerEvent::CommandRefused,
                refusal_of(reason),
            ),
            SendOutcome::Unknown => {}
        }
        let _ = self.chief_commit(
            proposal,
            |p| match outcome {
                SendOutcome::Accepted => p.apply_peer_state(ProposalState::QueuedAtMono),
                SendOutcome::Refused(reason) => p.apply_peer_state(ProposalState::Refused(reason)),
                SendOutcome::Unknown => p.mark_unknown(),
            },
            cx,
        );
    }

    /// The executor answered `peer.direct.send` (phase 6), or no answer came. An accepted send is
    /// in the session's queue (or already sent) there, so the card says `QueuedInSession` and
    /// `peer.command.status` moves it to `Sent`; a refusal or a lost answer behaves as for a
    /// command (the send is never repeated).
    fn peer_direct_sent(
        &mut self,
        desktop: &str,
        proposal: &str,
        outcome: SendOutcome,
        cx: &mut Context<Self>,
    ) {
        match &outcome {
            SendOutcome::Accepted => {
                self.peer_audit_command(desktop, proposal, PeerEvent::DirectAccepted, None)
            }
            SendOutcome::Refused(reason) => self.peer_audit_command(
                desktop,
                proposal,
                PeerEvent::DirectRefused,
                refusal_of(reason),
            ),
            SendOutcome::Unknown => {}
        }
        let _ = self.chief_commit(
            proposal,
            |p| match outcome {
                SendOutcome::Accepted => p.apply_peer_state(ProposalState::QueuedInSession),
                SendOutcome::Refused(reason) => p.apply_peer_state(ProposalState::Refused(reason)),
                SendOutcome::Unknown => p.mark_unknown(),
            },
            cx,
        );
    }

    /// The executor answered `peer.start` (phase 5), or no answer came. Same states as a command;
    /// an accepted start through a new Mono learns the Mono's id, so the card names it.
    fn peer_start_sent(
        &mut self,
        desktop: &str,
        proposal: &str,
        outcome: SendOutcome,
        mono_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        match &outcome {
            SendOutcome::Accepted => {
                self.peer_audit_command(desktop, proposal, PeerEvent::StartAccepted, None)
            }
            SendOutcome::Refused(reason) => self.peer_audit_command(
                desktop,
                proposal,
                PeerEvent::StartRefused,
                refusal_of(reason),
            ),
            SendOutcome::Unknown => {}
        }
        let accepted = matches!(outcome, SendOutcome::Accepted);
        let desktop_id = desktop.to_owned();
        let _ = self.chief_commit(
            proposal,
            |p| {
                match outcome {
                    SendOutcome::Accepted => p.apply_peer_state(ProposalState::QueuedAtMono)?,
                    SendOutcome::Refused(reason) => {
                        p.apply_peer_state(ProposalState::Refused(reason))?
                    }
                    SendOutcome::Unknown => p.mark_unknown()?,
                }
                // The Mono the executor created is now a real one: the card names it.
                if p.route.is_remote_new_mono()
                    && let Some(mono) = mono_id
                {
                    p.route = Route::remote(mono, desktop_id);
                }
                Ok(())
            },
            cx,
        );
        if accepted {
            let now = self.peer_now();
            let events = self.peer.hub.refresh_roster(desktop, now);
            self.peer_apply_events(events, cx);
        }
    }

    // ---- What Settings shows ----

    /// The linked desktops, for Settings.
    pub(crate) fn peer_desktop_rows(&self) -> Vec<DesktopRow> {
        self.peer
            .hub
            .links
            .executors
            .iter()
            .map(|link| {
                let (state, reason) = self.peer.hub.state_of(&link.desktop_id);
                DesktopRow {
                    id: link.desktop_id.clone(),
                    name: machine_label(&link.name),
                    state,
                    reason,
                    last_seen: self.peer.hub.last_seen(&link.desktop_id),
                    permission: self.peer.hub.permission_of(&link.desktop_id),
                }
            })
            .collect()
    }

    /// Unlink: this desktop forgets the link and its sealed token and stops dialing. The pairing
    /// itself is ended by revoking it on the other desktop or in the web app.
    pub(crate) fn peer_unlink(&mut self, desktop: &str, cx: &mut Context<Self>) {
        let Some(peer_id) = self
            .peer
            .hub
            .links
            .get(desktop)
            .map(|l| l.peer_id.clone().unwrap_or_default())
        else {
            return;
        };
        let (audit_peer, fingerprint) = self.peer_ids(desktop);
        audit::record_lifecycle(
            Lifecycle::Revoke,
            &audit_peer,
            &fingerprint,
            Transport::Peer,
            Some("unlinked on the primary"),
        );
        let now = self.peer_now();
        let events = self.peer.hub.unlink(desktop, now);
        self.peer_save();
        self.peer_apply_events(events, cx);
        self.peer.notice = None;
        if !peer_id.is_empty()
            && let Some(host) = attached_host()
        {
            cx.background_executor()
                .spawn(async move {
                    let _ = host.wipe_peer_token(&peer_id);
                })
                .detach();
        }
        cx.notify();
    }

    /// Asks every connected executor whose roster snapshot is old for a new one. The answer
    /// updates the snapshot when it comes; what the Chief reads meanwhile carries the old age.
    fn peer_refresh_stale(&mut self, cx: &mut Context<Self>) {
        let now = self.peer_now();
        let stale: Vec<String> = self
            .peer
            .hub
            .links
            .executors
            .iter()
            .filter(|l| {
                self.peer.hub.is_connected(&l.desktop_id)
                    && !self.peer.hub.roster_pending(&l.desktop_id)
                    && l.snapshot
                        .as_ref()
                        .is_none_or(|s| s.is_stale(now, ROSTER_MAX_AGE_MS))
            })
            .map(|l| l.desktop_id.clone())
            .collect();
        for desktop in stale {
            let events = self.peer.hub.refresh_roster(&desktop, now);
            self.peer_apply_events(events, cx);
        }
    }

    // ---- chief.desktops ----

    pub(super) fn chief_desktops(&mut self, call: mono::bridge::Call, cx: &mut Context<Self>) {
        self.peer_refresh_stale(cx);
        let now = self.peer_now();
        let states: Vec<(LinkState, Option<String>)> = self
            .peer
            .hub
            .links
            .executors
            .iter()
            .map(|l| self.peer.hub.state_of(&l.desktop_id))
            .collect();
        let facts: Vec<DesktopFact> = self
            .peer
            .hub
            .links
            .executors
            .iter()
            .zip(&states)
            .map(|(link, (state, reason))| DesktopFact {
                id: &link.desktop_id,
                name: &link.name,
                state: *state,
                reason: reason.as_deref(),
                permission: self.peer.hub.permission_of(&link.desktop_id),
                snapshot: link.snapshot.as_ref(),
            })
            .collect();
        let value = peer_overview::desktops_value(&facts, now);
        self.finish_call(call, Ok(value), cx);
    }

    // ---- Remote chief.overview ----

    /// `chief.overview {desktop}`: asks each machine (at most 3) for its rows and answers when
    /// all have answered or failed. A machine that is offline shows its last answer with its age.
    pub(super) fn chief_overview_remote(
        &mut self,
        call: mono::bridge::Call,
        cx: &mut Context<Self>,
    ) {
        let input = call.input.clone();
        let desktops = chief::desktop_ids(input["desktop"].as_str().unwrap_or_default());
        let status = input.get("status").and_then(Value::as_str);
        if let Some(status) = status
            && !matches!(status, "busy" | "idle")
        {
            return self.finish_call(
                call,
                Err("status is busy or idle for another desktop".into()),
                cx,
            );
        }
        let limit = input
            .get("limit")
            .and_then(Value::as_u64)
            .map_or(chief::OVERVIEW_DEFAULT, |n| n as usize)
            .clamp(1, chief::OVERVIEW_MAX);
        let mono = input.get("mono").and_then(Value::as_str).map(str::to_owned);
        let request = StatusRequest {
            mono_id: mono.clone(),
            project: input
                .get("project")
                .and_then(Value::as_str)
                .map(chief::unfence),
            limit: Some(limit),
        };
        self.peer_refresh_stale(cx);
        let now = self.peer_now();
        let op_id = self.peer.next_op;
        self.peer.next_op += 1;
        let mut op = ReadOp {
            call,
            desktops: desktops.clone(),
            waiting: HashSet::new(),
            live: HashMap::new(),
            missed: HashMap::new(),
            status: status.map(str::to_owned),
            query: input
                .get("query")
                .and_then(Value::as_str)
                .map(str::to_lowercase),
            mono,
            limit,
        };
        for id in &desktops {
            if self.peer.hub.links.get(id).is_none() {
                op.missed.insert(id.clone(), "unknown desktop");
            } else if self.peer.hub.is_connected(id) {
                op.waiting.insert(id.clone());
            } else {
                op.missed.insert(id.clone(), "offline");
            }
        }
        let asking: Vec<String> = desktops
            .iter()
            .filter(|id| op.waiting.contains(*id))
            .cloned()
            .collect();
        self.peer.ops.insert(op_id, op);
        let mut events = Vec::new();
        for id in asking {
            match self.peer.hub.read_status(&id, &request, op_id, now) {
                Ok(more) => events.extend(more),
                Err(_) => {
                    if let Some(op) = self.peer.ops.get_mut(&op_id) {
                        op.waiting.remove(&id);
                        op.missed.insert(id, "offline");
                    }
                }
            }
        }
        self.peer_apply_events(events, cx);
        self.peer_finish_op(op_id, cx);
    }

    fn peer_read_done(
        &mut self,
        desktop: &str,
        op_id: u64,
        result: CallResult,
        cx: &mut Context<Self>,
    ) {
        let Some(op) = self.peer.ops.get_mut(&op_id) else {
            return;
        };
        op.waiting.remove(desktop);
        match result {
            CallResult::Ok(value) => match serde_json::from_value::<StatusResult>(value) {
                Ok(rows) => {
                    op.live.insert(desktop.to_owned(), rows);
                }
                Err(_) => {
                    op.missed
                        .insert(desktop.to_owned(), "the answer could not be read");
                }
            },
            CallResult::Failed { .. } => {
                op.missed
                    .insert(desktop.to_owned(), "the other desktop refused");
            }
            CallResult::Timeout => {
                op.missed.insert(desktop.to_owned(), "no answer in time");
            }
            CallResult::Lost => {
                op.missed
                    .insert(desktop.to_owned(), "the connection was lost");
            }
        }
        self.peer_finish_op(op_id, cx);
    }

    /// Answers the Chief when every machine of the read has answered or failed.
    fn peer_finish_op(&mut self, op_id: u64, cx: &mut Context<Self>) {
        if !self
            .peer
            .ops
            .get(&op_id)
            .is_some_and(|op| op.waiting.is_empty())
        {
            return;
        }
        let Some(op) = self.peer.ops.remove(&op_id) else {
            return;
        };
        let now = self.peer_now();
        let filters = Filters {
            status: op.status.as_deref(),
            query: op.query.clone(),
            mono: op.mono.as_deref(),
        };
        let mut machines = Vec::new();
        let mut audited: Vec<(String, &'static str)> = Vec::new();
        for id in &op.desktops {
            let Some(link) = self.peer.hub.links.get(id) else {
                machines
                    .push(json!({"desktopId": id, "error": "Unknown desktop. Use chief.desktops"}));
                audited.push((id.clone(), "unknown"));
                continue;
            };
            let (state, reason) = self.peer.hub.state_of(id);
            let fact = DesktopFact {
                id,
                name: &link.name,
                state,
                reason: reason.as_deref(),
                permission: self.peer.hub.permission_of(id),
                snapshot: link.snapshot.as_ref(),
            };
            let (reading, outcome) = match op.live.get(id) {
                Some(rows) => (Reading::Live(rows.clone()), "ok"),
                None => (
                    Reading::Missed {
                        why: op.missed.get(id).copied().unwrap_or("offline"),
                        last: self.peer.hub.last_status.get(id).cloned(),
                    },
                    "missed",
                ),
            };
            machines.push(peer_overview::machine_value(
                &fact, &reading, &filters, op.limit, now,
            ));
            audited.push((id.clone(), outcome));
        }
        let dir = chief::dir(&self.chief_root());
        for (id, outcome) in audited {
            if let Err(error) =
                chief::append_remote_read_audit(&dir, now, &id, "chief.overview", outcome)
            {
                self.error = Some(format!("Could not write the Chief's command log: {error}"));
            }
        }
        self.finish_call(op.call, Ok(peer_overview::overview_value(machines)), cx);
    }

    // ---- chief.propose for another desktop ----

    /// Where a command for `session` of the executor `desktop` goes, from the Monos its last
    /// roster snapshot says own it. A session no Mono owns (or one outside what the desktop
    /// shared) is refused: there is no remote direct send.
    pub(super) fn chief_routing_remote(
        &self,
        desktop: &str,
        session: i64,
        wanted: Option<&str>,
    ) -> Result<Routing, String> {
        let snapshot = self
            .peer
            .hub
            .links
            .get(desktop)
            .and_then(|link| link.snapshot.as_ref())
            .ok_or("No roster of that desktop yet; ask again in a moment")?;
        match chief::owners_of_remote(snapshot, session) {
            Owners::One(owner) => match wanted {
                Some(w) if w != owner => Err("That Mono does not own this session".into()),
                _ => Ok(Routing::Route(Route::remote(owner, desktop))),
            },
            Owners::Many(owners) => match wanted {
                Some(w) if owners.iter().any(|o| o == w) => {
                    Ok(Routing::Route(Route::remote(w, desktop)))
                }
                Some(_) => Err("That Mono is not one of the owners of this session".into()),
                None => Ok(Routing::NeedsMono(owners)),
            },
            Owners::None => match wanted {
                Some(_) => Err("No Mono of that desktop owns this session; leave mono out".into()),
                None => self.peer_direct_route(desktop, snapshot, session),
            },
        }
    }

    /// The remote direct route for `session` of `desktop` (phase 6), or the reason there is none.
    /// Only when the link is `Connected` with `control`, the last roster says the desktop takes
    /// direct sends (`canDirect`), and the last `peer.status` rows (not older than
    /// [`STATUS_MAX_AGE_MS`]) list the session with no owners. Anything else keeps the refusal of
    /// a command to a session no Mono owns. The executor decides again on receive.
    fn peer_direct_route(
        &self,
        desktop: &str,
        snapshot: &ExecutorSnapshot,
        session: i64,
    ) -> Result<Routing, String> {
        let outside = "No Mono of that desktop owns this session, or it is outside what that desktop shared. A command to another desktop goes through one of its Monos";
        self.peer_command_ready(desktop)?;
        if !snapshot.can_direct {
            return Err(format!(
                "{outside}, and that desktop does not accept direct sends from this one"
            ));
        }
        let fresh = self
            .peer
            .hub
            .last_status
            .get(desktop)
            .filter(|(at, _)| self.peer_now().saturating_sub(*at) <= STATUS_MAX_AGE_MS)
            .map(|(_, rows)| rows);
        let unowned = fresh
            .and_then(|rows| rows.rows.iter().find(|row| row.session_id == session))
            .is_some_and(|row| row.owners.is_empty());
        if !unowned {
            return Err(format!(
                "{outside}. For a direct send the session must appear with no owner in a recent chief.overview of that desktop; read its overview first"
            ));
        }
        Ok(Routing::Route(Route::remote_direct(desktop)))
    }

    /// The link to `desktop` can take a command now: connected, confirmed with `control`.
    fn peer_command_ready(&self, desktop: &str) -> Result<(), String> {
        if self.peer.hub.links.get(desktop).is_none() {
            return Err("Unknown desktop. Use chief.desktops to see the linked desktops".into());
        }
        let (state, _) = self.peer.hub.state_of(desktop);
        if state != LinkState::Connected {
            return Err(format!(
                "That desktop is {} right now, so a command to it is refused. Try again when it is connected",
                state.as_str()
            ));
        }
        match self.peer.hub.permission_of(desktop) {
            Some(Permission::Control) => Ok(()),
            _ => Err("That desktop is read only on that machine".into()),
        }
    }

    pub(super) fn chief_propose_remote(
        &mut self,
        desktop: &str,
        session: i64,
        instruction: &str,
        wanted: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let open_remote = self
            .chief_proposals()
            .iter()
            .filter(|p| p.is_open() && p.route.remote_desktop().is_some())
            .count();
        if open_remote >= chief::MAX_OPEN {
            return Err(format!(
                "{} commands for other desktops are already waiting for the owner; they must be sent or cancelled first",
                chief::MAX_OPEN
            ));
        }
        chief::can_open(self.chief_proposals())?;
        self.peer_command_ready(desktop)?;
        if self
            .peer
            .hub
            .links
            .get(desktop)
            .is_none_or(|link| link.snapshot.is_none())
        {
            let now = self.peer_now();
            let events = self.peer.hub.refresh_roster(desktop, now);
            self.peer_apply_events(events, cx);
        }
        let route = match self.chief_routing_remote(desktop, session, wanted)? {
            Routing::NeedsMono(owners) => {
                let name = self
                    .peer
                    .hub
                    .links
                    .get(desktop)
                    .map(|l| l.name.clone())
                    .unwrap_or_default();
                let nonce = peer_overview::machine_nonce(&name);
                let candidates: Vec<Value> = owners
                    .iter()
                    .filter_map(|id| {
                        self.peer
                            .hub
                            .links
                            .get(desktop)?
                            .snapshot
                            .as_ref()?
                            .mono(id)
                            .map(|m| {
                                json!({"id": m.mono_id, "name": chief::fence_untrusted(&clean_line(&m.name, 60), &nonce)})
                            })
                    })
                    .collect();
                return Ok(
                    json!({"status": "needsMono", "desktopId": desktop, "candidates": candidates}),
                );
            }
            Routing::Route(route) => route,
        };
        if let Route::ViaMono { mono_id, .. } = &route
            && !route.is_remote_direct()
        {
            let takes = self
                .peer
                .hub
                .links
                .get(desktop)
                .and_then(|l| l.snapshot.as_ref())
                .and_then(|s| s.mono(mono_id))
                .is_some_and(|m| m.can_command);
            if !takes {
                return Err("That Mono cannot take commands on that desktop right now".into());
            }
        }
        // What the card shows of the session comes from the last rows that desktop sent.
        let (title, project, branch) = self
            .peer
            .hub
            .last_status
            .get(desktop)
            .and_then(|(_, rows)| rows.rows.iter().find(|row| row.session_id == session))
            .map(|row| {
                (
                    clean_line(&row.title, 160),
                    clean_line(&row.project, 120),
                    row.branch
                        .as_deref()
                        .map(|b| clean_line(b, 80))
                        .filter(|b| !b.is_empty()),
                )
            })
            .unwrap_or_default();
        let proposal = Proposal::new(
            self.peer_now(),
            session,
            &title,
            &project,
            branch,
            route.clone(),
            instruction,
            Surface::Desktop,
        )?;
        let id = proposal.id.clone();
        self.roster
            .chief
            .as_mut()
            .ok_or("The Chief is turned off")?
            .add_proposal(proposal.clone())?;
        self.chief_recorded(&proposal, cx);
        Ok(json!({
            "proposalId": id,
            "status": "awaitingOwner",
            "route": route,
            "desktopId": desktop,
            "notes": [],
        }))
    }

    // ---- Send for another desktop ----

    /// The owner's Send on a card routed through a Mono of another desktop. Only a click on this
    /// desktop sends it. The link and the snapshot are checked again; then `peer.command.send`
    /// goes out and the card waits for the executor's answer (`QueuedAtPeer`). An offline link
    /// refuses with `offline` and nothing is queued anywhere.
    pub(super) fn chief_confirm_remote(
        &mut self,
        mut proposal: Proposal,
        surface: Surface,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if surface != Surface::Desktop {
            return Err(
                "needs_desktop: send this command from the desktop that proposed it".into(),
            );
        }
        if proposal.route.is_remote_direct() {
            return self.chief_confirm_remote_direct(proposal, cx);
        }
        let (Some(desktop), Route::ViaMono { mono_id, .. }) = (
            proposal.route.remote_desktop().map(str::to_owned),
            proposal.route.clone(),
        ) else {
            return Err("This proposal has no desktop".into());
        };
        let session = proposal.session_id.ok_or("This proposal has no session")?;
        let now = self.peer_now();
        if !self.peer.hub.is_connected(&desktop) {
            // Nothing is written or queued; the owner retries when the desktop is back.
            proposal.confirm_via_peer(now)?;
            proposal.apply_peer_state(ProposalState::Refused(Refusal::Offline.as_str().into()))?;
            let id = proposal.id.clone();
            self.chief_store(proposal, cx);
            self.peer_audit_command(
                &desktop,
                &id,
                PeerEvent::CommandRefused,
                Some(Refusal::Offline),
            );
            return Ok(());
        }
        self.peer_command_ready(&desktop)?;
        let changed = "Who owns this session on that desktop changed. Cancel this card and ask the Chief again";
        match self.chief_routing_remote(&desktop, session, Some(&mono_id)) {
            Ok(Routing::Route(now_route)) if now_route == proposal.route => {}
            _ => return Err(changed.into()),
        }
        proposal.surface = surface;
        let send = CommandSend {
            proposal_id: proposal.id.clone(),
            mono_id,
            session_id: session,
            instruction: proposal.instruction.clone(),
            created_at: now,
        };
        proposal.confirm_via_peer(now)?;
        let id = proposal.id.clone();
        match self.peer.hub.send_command(&desktop, &send, now) {
            Ok(events) => {
                self.chief_store(proposal, cx);
                self.peer_apply_events(events, cx);
            }
            Err(outcome) => {
                let reason = match outcome {
                    SendOutcome::Refused(reason) => reason,
                    _ => Refusal::Offline.as_str().to_owned(),
                };
                let refusal = refusal_of(&reason);
                proposal.apply_peer_state(ProposalState::Refused(reason))?;
                self.chief_store(proposal, cx);
                self.peer_audit_command(&desktop, &id, PeerEvent::CommandRefused, refusal);
            }
        }
        Ok(())
    }

    /// The owner's Send on a card routed straight to a session of another desktop (phase 6).
    /// Only a click on this desktop sends it (the caller refused any other surface). The link,
    /// `control`, the executor's `canDirect` and the session still being unowned in the last
    /// snapshot and status rows are checked again; then `peer.direct.send` goes out and the card
    /// waits for the executor's answer (`QueuedAtPeer`). An offline link refuses with `offline`
    /// and nothing is queued anywhere. A lost answer becomes `Unknown` and is asked with
    /// `peer.command.status`, never sent again.
    fn chief_confirm_remote_direct(
        &mut self,
        mut proposal: Proposal,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(desktop) = proposal.route.remote_desktop().map(str::to_owned) else {
            return Err("This proposal has no desktop".into());
        };
        let session = proposal.session_id.ok_or("This proposal has no session")?;
        let now = self.peer_now();
        if !self.peer.hub.is_connected(&desktop) {
            // Nothing is written or queued; the owner retries when the desktop is back.
            proposal.confirm_via_peer(now)?;
            proposal.apply_peer_state(ProposalState::Refused(Refusal::Offline.as_str().into()))?;
            let id = proposal.id.clone();
            self.chief_store(proposal, cx);
            self.peer_audit_command(
                &desktop,
                &id,
                PeerEvent::DirectRefused,
                Some(Refusal::Offline),
            );
            return Ok(());
        }
        self.peer_command_ready(&desktop)?;
        let changed = "What that desktop allows, or who owns this session there, changed. Cancel this card and ask the Chief again";
        match self.chief_routing_remote(&desktop, session, None) {
            Ok(Routing::Route(now_route)) if now_route == proposal.route => {}
            _ => return Err(changed.into()),
        }
        proposal.surface = Surface::Desktop;
        let send = DirectSend {
            proposal_id: proposal.id.clone(),
            session_id: session,
            instruction: proposal.instruction.clone(),
            created_at: now,
        };
        proposal.confirm_via_peer(now)?;
        let id = proposal.id.clone();
        match self.peer.hub.send_direct(&desktop, &send, now) {
            Ok(events) => {
                self.chief_store(proposal, cx);
                self.peer_apply_events(events, cx);
            }
            Err(outcome) => {
                let reason = match outcome {
                    SendOutcome::Refused(reason) => reason,
                    _ => Refusal::Offline.as_str().to_owned(),
                };
                let refusal = refusal_of(&reason);
                proposal.apply_peer_state(ProposalState::Refused(reason))?;
                self.chief_store(proposal, cx);
                self.peer_audit_command(&desktop, &id, PeerEvent::DirectRefused, refusal);
            }
        }
        Ok(())
    }

    // ---- chief.proposeStart for another desktop (phase 5) ----

    /// The refusal for another open remote card when [`chief::MAX_OPEN`] already wait.
    fn peer_open_cap(&self) -> Result<(), String> {
        let open_remote = self
            .chief_proposals()
            .iter()
            .filter(|p| p.is_open() && p.route.remote_desktop().is_some())
            .count();
        if open_remote >= chief::MAX_OPEN {
            return Err(format!(
                "{} commands for other desktops are already waiting for the owner; they must be sent or cancelled first",
                chief::MAX_OPEN
            ));
        }
        chief::can_open(self.chief_proposals())
    }

    /// The last roster snapshot of `desktop`, asking for one when there is none.
    fn peer_snapshot(
        &mut self,
        desktop: &str,
        cx: &mut Context<Self>,
    ) -> Result<ExecutorSnapshot, String> {
        if self
            .peer
            .hub
            .links
            .get(desktop)
            .is_none_or(|link| link.snapshot.is_none())
        {
            let now = self.peer_now();
            let events = self.peer.hub.refresh_roster(desktop, now);
            self.peer_apply_events(events, cx);
        }
        self.peer
            .hub
            .links
            .get(desktop)
            .and_then(|link| link.snapshot.clone())
            .ok_or_else(|| "No roster of that desktop yet; ask again in a moment".into())
    }

    /// The project `wanted` names among the projects `snapshot` says that desktop shares for
    /// starts: its id, else its name when exactly one has it. Returns the id and the name the
    /// card shows (cleaned).
    fn peer_resolve_project(
        snapshot: &ExecutorSnapshot,
        wanted: &str,
    ) -> Result<(String, String), String> {
        let wanted = chief::unfence(wanted);
        let wanted = wanted.trim();
        let mut shared: Vec<(&str, &str)> = snapshot
            .projects
            .iter()
            .map(|p| (p.id.as_str(), p.name.as_str()))
            .collect();
        // A Mono's own projects are shared too (the snapshot lists them with their Mono).
        for mono in &snapshot.monos {
            for project in &mono.projects {
                if !shared.iter().any(|(id, _)| *id == project.id) {
                    shared.push((project.id.as_str(), project.name.as_str()));
                }
            }
        }
        if let Some((id, name)) = shared.iter().find(|(id, _)| *id == wanted) {
            return Ok(((*id).to_owned(), clean_line(name, 120)));
        }
        let named: Vec<&(&str, &str)> = shared
            .iter()
            .filter(|(_, name)| clean_line(name, 120).eq_ignore_ascii_case(wanted))
            .collect();
        match named.as_slice() {
            [(id, name)] => Ok(((*id).to_owned(), clean_line(name, 120))),
            [] => Err(
                "That desktop did not share this project for starts. Use chief.desktops and chief.overview to see what it shares"
                    .into(),
            ),
            _ => Err("Several projects of that desktop have that name; use its id".into()),
        }
    }

    /// The link to `desktop` can take a start now: connected, confirmed with `control`.
    fn peer_start_ready(&self, desktop: &str) -> Result<(), String> {
        self.peer_command_ready(desktop)
    }

    /// Where a start for `project` on `desktop` goes, from the last snapshot only: through the
    /// Mono `wanted` or the only Mono that covers the project and takes starts; through a new Mono
    /// (`create`) only when the desktop allows it and no usable Mono covers the project. Never a
    /// direct start.
    fn peer_start_routing(
        snapshot: &ExecutorSnapshot,
        desktop: &str,
        project: &str,
        wanted: Option<&str>,
        create: bool,
    ) -> Result<Routing, String> {
        let covering: Vec<&str> = snapshot
            .monos
            .iter()
            .filter(|m| m.can_start && m.projects.iter().any(|p| p.id == project))
            .map(|m| m.mono_id.as_str())
            .collect();
        if create {
            if wanted.is_some() {
                return Err("Name a mono or pass createMono true, not both".into());
            }
            if !covering.is_empty() {
                return Err(
                    "A Mono of that desktop already covers this project; start it through that Mono (pass mono)"
                        .into(),
                );
            }
            if !snapshot.can_create_mono {
                return Err(
                    "That desktop does not allow creating a Mono for a start (it is off, or the limit of created Monos is reached)"
                        .into(),
                );
            }
            if !snapshot.has_project(project) {
                return Err("That desktop did not share this project for starts".into());
            }
            return Ok(Routing::Route(Route::remote_new_mono(desktop)));
        }
        match (covering.as_slice(), wanted) {
            (_, Some(w)) if covering.contains(&w) => Ok(Routing::Route(Route::remote(w, desktop))),
            (_, Some(_)) => Err(
                "That Mono is not one of the Monos of that desktop that cover this project and take starts"
                    .into(),
            ),
            ([], None) => Err(
                "No Mono of that desktop that takes starts covers this project. Starting new work on another desktop only goes through one of its Monos; if it allows it, pass createMono true"
                    .into(),
            ),
            ([only], None) => Ok(Routing::Route(Route::remote(*only, desktop))),
            (many, None) => Ok(Routing::NeedsMono(
                many.iter().map(|id| (*id).to_owned()).collect(),
            )),
        }
    }

    /// `chief.proposeStart {desktop, ...}`: refused at propose time unless the link is connected
    /// with `control`, the roster snapshot lists the project, and a Mono that covers it takes
    /// starts (or the desktop allows a new Mono and none covers it). The card is drawn from the
    /// stored record; nothing is sent until the owner clicks Send on this desktop.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn chief_propose_start_remote(
        &mut self,
        desktop: &str,
        project: &str,
        instruction: &str,
        wanted: Option<&str>,
        title: Option<String>,
        create: bool,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        self.peer_open_cap()?;
        self.peer_start_ready(desktop)?;
        let snapshot = self.peer_snapshot(desktop, cx)?;
        let (project_id, project_name) = Self::peer_resolve_project(&snapshot, project)?;
        let route = match Self::peer_start_routing(&snapshot, desktop, &project_id, wanted, create)?
        {
            Routing::NeedsMono(covering) => {
                let name = self
                    .peer
                    .hub
                    .links
                    .get(desktop)
                    .map(|l| l.name.clone())
                    .unwrap_or_default();
                let nonce = peer_overview::machine_nonce(&name);
                let candidates: Vec<Value> = covering
                    .iter()
                    .filter_map(|id| {
                        snapshot.mono(id).map(|m| {
                            json!({"id": m.mono_id, "name": chief::fence_untrusted(&clean_line(&m.name, 60), &nonce)})
                        })
                    })
                    .collect();
                return Ok(
                    json!({"status": "needsMono", "desktopId": desktop, "candidates": candidates}),
                );
            }
            Routing::Route(route) => route,
        };
        let proposal = Proposal::new_start(
            self.peer_now(),
            &project_id,
            &project_name,
            title,
            route.clone(),
            instruction,
            Surface::Desktop,
        )?;
        let id = proposal.id.clone();
        self.roster
            .chief
            .as_mut()
            .ok_or("The Chief is turned off")?
            .add_proposal(proposal.clone())?;
        self.chief_recorded(&proposal, cx);
        Ok(json!({
            "proposalId": id,
            "status": "awaitingOwner",
            "route": route,
            "desktopId": desktop,
            "notes": [],
        }))
    }

    /// The owner's Send on a start card routed to another desktop. Only a click on this desktop
    /// sends it. The link and the snapshot are checked again (the Mono still covers the project
    /// and takes starts, or the desktop still allows a new Mono); then `peer.start` goes out and
    /// the card waits for the executor's answer (`QueuedAtPeer`). An offline link refuses with
    /// `offline` and nothing is queued anywhere. A lost answer becomes `Unknown` and is asked
    /// with `peer.command.status`, never sent again.
    pub(super) fn chief_confirm_remote_start(
        &mut self,
        mut proposal: Proposal,
        project: &str,
        title: Option<String>,
        surface: Surface,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if surface != Surface::Desktop {
            return Err(
                "needs_desktop: send this command from the desktop that proposed it".into(),
            );
        }
        let Some(desktop) = proposal.route.remote_desktop().map(str::to_owned) else {
            return Err("This proposal has no desktop".into());
        };
        let now = self.peer_now();
        if !self.peer.hub.is_connected(&desktop) {
            // Nothing is written or queued; the owner retries when the desktop is back.
            proposal.confirm_via_peer(now)?;
            proposal.apply_peer_state(ProposalState::Refused(Refusal::Offline.as_str().into()))?;
            let id = proposal.id.clone();
            self.chief_store(proposal, cx);
            self.peer_audit_command(
                &desktop,
                &id,
                PeerEvent::StartRefused,
                Some(Refusal::Offline),
            );
            return Ok(());
        }
        self.peer_start_ready(&desktop)?;
        let snapshot = self
            .peer
            .hub
            .links
            .get(&desktop)
            .and_then(|link| link.snapshot.clone())
            .ok_or("No roster of that desktop yet; ask again in a moment")?;
        let changed = "What that desktop allows changed. Cancel this card and ask the Chief again";
        let create = proposal.route.is_remote_new_mono();
        let wanted = match &proposal.route {
            Route::ViaMono { mono_id, .. } if !create => Some(mono_id.clone()),
            _ => None,
        };
        match Self::peer_start_routing(&snapshot, &desktop, project, wanted.as_deref(), create) {
            Ok(Routing::Route(now_route)) if now_route == proposal.route => {}
            _ => return Err(changed.into()),
        }
        proposal.surface = surface;
        let send = StartSend {
            proposal_id: proposal.id.clone(),
            project: project.to_owned(),
            instruction: proposal.instruction.clone(),
            title,
            mono_id: wanted,
            create_mono: create.then(|| CreateMono {
                name: clean_line(&proposal.project, MONO_NAME_MAX),
            }),
            created_at: now,
        };
        proposal.confirm_via_peer(now)?;
        let id = proposal.id.clone();
        match self.peer.hub.send_start(&desktop, &send, now) {
            Ok(events) => {
                self.chief_store(proposal, cx);
                self.peer_apply_events(events, cx);
            }
            Err(outcome) => {
                let reason = match outcome {
                    SendOutcome::Refused(reason) => reason,
                    _ => Refusal::Offline.as_str().to_owned(),
                };
                let refusal = refusal_of(&reason);
                proposal.apply_peer_state(ProposalState::Refused(reason))?;
                self.chief_store(proposal, cx);
                self.peer_audit_command(&desktop, &id, PeerEvent::StartRefused, refusal);
            }
        }
        Ok(())
    }
}
