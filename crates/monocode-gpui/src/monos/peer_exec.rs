//! The executor side of the desktop peers feature in the Monos manager: the commands accepted
//! from a primary desktop (`Roster.peer_commands`), the peer admission a bound send is checked
//! against, and the revoke sweep.
//!
//! The decisions are the core's (`mono::peer_commands`, `mobile::peer_link::executor`); this file
//! applies their side effects: the Mono's outbox, the session follow-up queues, the saved roster
//! and the audit lines. A command waits as `QueuedAtMono` in a Mono's outbox with the usual
//! header, the source line and a fresh local proposal id; the Mono sends it with
//! `sessions.send {proposalId}`, which `chief_check_bound` checks (and admits the peer again).
use super::Monos;
use crate::runtime::{Database, locked};
use gpui::{App, Context, Global};
use monocode_core::mobile::{
    audit::{self, PeerEvent, PeerRecord, PeerSessionRecord},
    host::Device,
    peer_access::PeerDenylist,
    peer_link::executor::{
        self, ExecutorData, SendContext, SendDecision, SourceExchange, SourceMono,
    },
    peer_push::PushLimiter,
    peer_wire::{
        CommandNotice, CommandSend, ProjectRef, PushStatus, ReadSessionRequest, Refusal, SendReply,
    },
    policy::{Denial, PeerFlags},
    web_link::attached_host,
};
use monocode_core::mono::{
    self,
    peer_commands::{self, RevokeSweep},
};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// What the peer admission reads: the toggles, the confirmed peer rows and the deny list. The
/// app reads them from the mobile host; a test installs a [`PeerAccessOverride`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PeerAccess {
    pub flags: PeerFlags,
    pub rows: Vec<Device>,
    pub deny: PeerDenylist,
}

impl PeerAccess {
    /// The confirmed peer row with this server peer id.
    pub(crate) fn row(&self, peer_id: &str) -> Option<Device> {
        self.rows
            .iter()
            .find(|row| {
                row.server_device_id
                    .as_deref()
                    .is_some_and(|id| id.eq_ignore_ascii_case(peer_id))
            })
            .cloned()
    }

    /// The server peer ids whose commands may still go out: the feature on, the row confirmed
    /// and off the deny list, with `control`, `acceptCommands` and the executor's own toggle
    /// (the admission a bound send is checked against).
    fn admitted_ids(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|row| peer_commands::peer_admission(Some(row), &self.flags, &self.deny).is_ok())
            .filter_map(|row| row.server_device_id.clone())
            .collect()
    }
}

/// Tests install this to stand in for the mobile host.
pub(crate) struct PeerAccessOverride(pub PeerAccess);
impl Global for PeerAccessOverride {}

/// The peer admission data now, or `None` when there is no mobile host (and no test override):
/// then nothing can be admitted and nothing may be swept.
pub(crate) fn current(cx: &App) -> Option<PeerAccess> {
    if let Some(access) = cx.try_global::<PeerAccessOverride>() {
        return Some(access.0.clone());
    }
    let host = attached_host()?;
    let status = host.peer_status();
    Some(PeerAccess {
        flags: status.flags,
        rows: status.rows,
        deny: host.peer_denylist(),
    })
}

/// Which commands a revoke sweep ends.
pub(crate) enum SweepScope<'a> {
    /// One peer: the server peer id and its key fingerprint, for the audit line.
    Peer {
        peer_id: &'a str,
        fingerprint: &'a str,
    },
    /// Every peer, for the feature switch.
    All,
}

impl Monos {
    /// The Monos as the executor's data source reports them. `projects` are the rail's projects
    /// as (path, name); a Mono's project ids are the ones the phone catalog uses.
    pub(crate) fn peer_source_monos(
        &self,
        projects: &[(String, String)],
        cx: &App,
    ) -> Vec<SourceMono> {
        self.roster
            .monos
            .iter()
            .map(|mono| SourceMono {
                id: mono.id.clone(),
                name: mono.label(),
                status: monocode_core::mobile::peer_wire::canonical_status(
                    if mono.unavailable_session.is_some() {
                        "unavailable"
                    } else if self.chats.get(&mono.id).is_some_and(|c| c.read(cx).busy) {
                        "busy"
                    } else {
                        "idle"
                    },
                )
                .to_owned(),
                projects: mono
                    .projects
                    .iter()
                    .map(|path| ProjectRef {
                        id: crate::shell::Shell::mobile_project_id(path),
                        name: projects
                            .iter()
                            .find(|(known, _)| {
                                monocode_core::files::path_key(known)
                                    == monocode_core::files::path_key(path)
                            })
                            .map_or_else(
                                || {
                                    path.trim_end_matches(['/', '\\'])
                                        .rsplit(['/', '\\'])
                                        .next()
                                        .unwrap_or(path)
                                        .to_owned()
                                },
                                |(_, name)| name.clone(),
                            ),
                    })
                    .collect(),
                owned_sessions: mono
                    .launches
                    .iter()
                    .filter(|launch| !launch.dismissed)
                    .map(|launch| launch.session_id)
                    .collect(),
                chat_available: mono.unavailable_session.is_none(),
            })
            .collect()
    }

    /// A `peer.command.send` from the primary behind `row`, answered as the wire does. Validates
    /// through the core (`executor::receive_send`: well formed, admitted, clock window,
    /// idempotency, rate cap, selection), writes the audit lines, stores the command under a
    /// fresh local id and queues the message to the owning Mono's outbox. `now_ms` is the
    /// caller's clock, so tests inject theirs.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn peer_command_send(
        &mut self,
        request: &CommandSend,
        row: &Device,
        flags: &PeerFlags,
        deny: &PeerDenylist,
        data: &dyn ExecutorData,
        now_ms: u64,
        cx: &mut Context<Self>,
    ) -> SendReply {
        let peer_id = row.server_device_id.clone().unwrap_or_default();
        let record = |event: PeerEvent, proposal: Option<&str>, reason: Option<Refusal>| {
            audit::record_peer_event(&PeerRecord {
                event,
                peer_id: &peer_id,
                fingerprint: &row.fingerprint,
                proposal_id: proposal,
                remote_id: Some(&request.proposal_id),
                mono_id: Some(&request.mono_id),
                reason,
                count: None,
            });
        };
        record(PeerEvent::CommandReceived, None, None);
        let outbox_id = mono::new_id();
        let ctx = SendContext {
            now_ms,
            row: Some(row),
            flags,
            deny,
            outbox_id: &outbox_id,
        };
        let decision = executor::receive_send(&ctx, &self.roster, data, request);
        let command = match decision {
            SendDecision::Replay(reply) => return reply,
            SendDecision::Refused(reason) => {
                record(PeerEvent::CommandRefused, None, Some(reason));
                return SendReply::refused(reason);
            }
            SendDecision::Accept(command) => *command,
        };
        let local_id = command.proposal.id.clone();
        let text = executor::message_text(&command.proposal, &row.name);
        // Stored before the message is queued, so the Mono's turn finds its command.
        peer_commands::trim_peer_commands(&mut self.roster.peer_commands, now_ms);
        self.roster.peer_commands.push(command);
        let queued = self.enqueue_with(&request.mono_id, outbox_id, text, Vec::new(), true, cx);
        if queued.is_none() {
            self.roster
                .peer_commands
                .retain(|c| c.proposal.id != local_id);
            record(PeerEvent::CommandRefused, None, Some(Refusal::UnknownMono));
            return SendReply::refused(Refusal::UnknownMono);
        }
        record(PeerEvent::CommandAccepted, Some(&local_id), None);
        self.peer_command_recorded(&local_id, cx);
        SendReply::QueuedAtMono
    }

    /// The revoke sweep of one peer or of every peer: every command not finished moves to
    /// `Failed("revoked")`, its outbox entry leaves the Mono (so it is never delivered), and its
    /// follow-up entry leaves the session queue unless it was delivered. A command already `Sent`
    /// is history. Writes one audit line with the count and saves. Returns how many commands
    /// were ended.
    pub(crate) fn peer_revoke_sweep(&mut self, scope: SweepScope, cx: &mut Context<Self>) -> usize {
        let sweep: RevokeSweep = match &scope {
            SweepScope::Peer { peer_id, .. } => {
                peer_commands::peer_revoked(&mut self.roster.peer_commands, peer_id)
            }
            SweepScope::All => peer_commands::revoke_all(&mut self.roster.peer_commands),
        };
        for (mono_id, outbox_id) in &sweep.outbox {
            if let Some(mono) = self.roster.get_mut(mono_id) {
                mono.outbox.retain(|message| message.id != *outbox_id);
            }
        }
        let follow_ups: Vec<(i64, String)> = sweep
            .follow_ups
            .iter()
            .filter_map(|follow_up| {
                self.roster.peer_commands.iter().find_map(|c| {
                    (c.proposal.follow_up_id.as_deref() == Some(follow_up))
                        .then(|| c.proposal.session_id.map(|s| (s, follow_up.clone())))
                        .flatten()
                })
            })
            .collect();
        let mut failed = sweep.failed.clone();
        let mut resolved: Vec<String> = Vec::new();
        for (session, follow_up) in follow_ups {
            let removed = self.peer_dequeue_follow_up(session, &follow_up, cx);
            if let Some((id, did_fail)) =
                peer_commands::follow_up_swept(&mut self.roster.peer_commands, &follow_up, removed)
            {
                if did_fail {
                    failed.push(id);
                } else {
                    resolved.push(id);
                }
            }
        }
        for id in failed.iter().chain(resolved.iter()) {
            self.peer_command_recorded(id, cx);
        }
        if !failed.is_empty() || !resolved.is_empty() {
            self.save(cx);
        }
        let (peer_id, fingerprint) = match scope {
            SweepScope::Peer {
                peer_id,
                fingerprint,
            } => (peer_id, fingerprint),
            SweepScope::All => ("all", ""),
        };
        audit::record_peer_event(&PeerRecord {
            event: PeerEvent::RevokeSweep,
            peer_id,
            fingerprint,
            proposal_id: None,
            remote_id: None,
            mono_id: None,
            reason: None,
            count: Some(failed.len()),
        });
        failed.len()
    }

    /// Takes a queued command out of its session's follow-up queue: the loaded session when
    /// there is one, else the saved queue. True only when the entry was really removed. A loaded
    /// session that refuses (the provider is taking the message) is never bypassed by editing the
    /// saved queue under its live view.
    fn peer_dequeue_follow_up(
        &mut self,
        session: i64,
        follow_up: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let view = self
            .owner
            .upgrade()
            .and_then(|owner| owner.read(cx).mono_session_entity(session));
        if let Some(view) = view {
            return view.update(cx, |view, cx| view.chief_dequeue(follow_up, cx));
        }
        let Ok(store) = locked(&self.store) else {
            return false;
        };
        let Ok(mut state) = store.follow_ups(session) else {
            return false;
        };
        let before = state.messages.len();
        state.messages.retain(|m| m.id != follow_up);
        if state.messages.len() == before {
            return false;
        }
        state.revision += 1;
        store.save_follow_ups(session, &state).is_ok()
    }

    /// Sweeps every peer command whose peer is no longer served: the row is gone or denied, or
    /// the feature is off. Run on a timer by the shell, so a revoke seen anywhere (the grants
    /// refresh, another window of Settings) ends what it should. A no-op without a mobile host.
    pub(crate) fn peer_sweep_unadmitted(&mut self, cx: &mut Context<Self>) -> usize {
        let Some(access) = current(cx) else {
            return 0;
        };
        let admitted = access.admitted_ids();
        let mut ended = 0;
        let mut seen: Vec<String> = Vec::new();
        let peers: Vec<String> = self
            .roster
            .peer_commands
            .iter()
            .filter(|c| c.is_live())
            .map(|c| c.peer_id.clone())
            .collect();
        for peer in peers {
            if seen.contains(&peer) || admitted.iter().any(|id| id.eq_ignore_ascii_case(&peer)) {
                continue;
            }
            seen.push(peer.clone());
            ended += self.peer_revoke_sweep(
                SweepScope::Peer {
                    peer_id: &peer,
                    fingerprint: "",
                },
                cx,
            );
        }
        ended
    }
}

// ---- peer.readSession ----

/// The last `limit` exchanges of a local session, raw text, oldest first. A session of a remote
/// project is never loaded here (that would reach over the network on the UI thread): it reads
/// as having no text.
pub(crate) fn session_exchanges(
    store: &Database,
    session: i64,
    limit: usize,
) -> Option<Vec<SourceExchange>> {
    let db = locked(store).ok()?;
    if db.remote_session(session).ok()?.is_some() {
        return None;
    }
    let transcript = db.load(session).ok()?;
    Some(
        super::chief::last_exchanges(&transcript.rows, limit)
            .into_iter()
            .map(|(user, assistant)| SourceExchange { user, assistant })
            .collect(),
    )
}

/// Answers `peer.readSession` for the peer behind `row`: the core decides (grant, selection,
/// cleaning) and this writes the audit line, ids only, for every call, allowed or refused.
pub(crate) fn peer_read_session(
    data: &dyn ExecutorData,
    row: &Device,
    flags: &PeerFlags,
    params: &Value,
) -> Result<monocode_core::mobile::peer_wire::ReadSessionResult, Denial> {
    let peer_id = row.server_device_id.clone().unwrap_or_default();
    let request: Option<ReadSessionRequest> = serde_json::from_value(params.clone()).ok();
    let session_id = request.as_ref().map(|r| r.session_id);
    let result = match &request {
        Some(request) => executor::read_session(data, row, flags, request),
        None => Err(Denial {
            code: monocode_core::mobile::policy::Code::Unsupported,
            error: "Invalid peer request".into(),
        }),
    };
    let (event, reason) = match &result {
        Ok(_) => (PeerEvent::ReadSession, None),
        Err(denial) => (PeerEvent::ReadSessionRefused, Some(denial.code.as_str())),
    };
    audit::record_peer_session_event(&PeerSessionRecord {
        event,
        peer_id: &peer_id,
        fingerprint: &row.fingerprint,
        session_id,
        proposal_id: None,
        reason,
    });
    result
}

// ---- Pushes to the peers ----

/// What this desktop, as an executor, has pushed to its peers. Memory only.
#[derive(Default)]
pub(crate) struct PeerPushState {
    limiter: PushLimiter,
    /// The busy flag of each session at the last look; a push goes out only when it changes.
    busy: HashMap<i64, bool>,
    /// The server peer ids the limiter holds state for.
    known: HashSet<String>,
    /// The last notice pushed for each local command, so one state is told once.
    notices: HashMap<String, CommandNotice>,
}

/// Tests install this to see what would be pushed: (server peer id, envelope).
#[derive(Clone, Default)]
pub(crate) struct PeerPushLog(pub Rc<RefCell<Vec<(String, Value)>>>);
impl Global for PeerPushLog {}

fn push_out(peer_id: &str, envelope: Value, cx: &App) {
    if let Some(log) = cx.try_global::<PeerPushLog>() {
        log.0.borrow_mut().push((peer_id.to_owned(), envelope));
        return;
    }
    if let Some(host) = attached_host() {
        host.peer_push(Some(peer_id), envelope);
    }
}

impl PeerAccess {
    /// Whether any peer may be pushed to at all.
    pub(crate) fn has_pushable(&self) -> bool {
        !self.pushable_ids().is_empty()
    }

    /// The server peer ids that may be pushed to at all: a confirmed peer row, off the deny
    /// list, while the feature is on.
    fn pushable_ids(&self) -> HashSet<String> {
        if !self.flags.enabled {
            return HashSet::new();
        }
        self.rows
            .iter()
            .filter(|row| row.kind == monocode_core::mobile::DeviceKind::Peer)
            .filter(|row| !self.deny.contains(&row.fingerprint))
            .filter_map(|row| row.server_device_id.clone())
            .collect()
    }
}

impl Monos {
    /// A session of this desktop flipped busy or idle: tells the confirmed peers that see it
    /// (`executor::push_targets`: selection, confirmed, not denied, feature on), at most once per
    /// change and within the per-peer cap (`PushLimiter`). The first look at a session only
    /// records its state. A peer that is no longer served is forgotten, so a peer that comes
    /// back is told afresh.
    pub(crate) fn peer_push_flips(
        &mut self,
        data: &dyn ExecutorData,
        now_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(access) = current(cx) else {
            return;
        };
        let pushable = access.pushable_ids();
        let gone: Vec<String> = self
            .peer_push
            .known
            .iter()
            .filter(|id| !pushable.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            self.peer_push.limiter.forget_peer(&id);
            self.peer_push.known.remove(&id);
        }
        let mut next: HashMap<i64, bool> = HashMap::new();
        let mut flips: Vec<(i64, bool)> = Vec::new();
        for session in data.sessions() {
            if let Some(before) = self.peer_push.busy.get(&session.id)
                && *before != session.busy
            {
                flips.push((session.id, session.busy));
            }
            next.insert(session.id, session.busy);
        }
        self.peer_push.busy = next;
        for (session, busy) in flips {
            for peer in
                executor::push_targets(data, &access.rows, &access.flags, &access.deny, session)
            {
                if !self
                    .peer_push
                    .limiter
                    .offer_status(&peer, session, busy, now_ms)
                {
                    continue;
                }
                self.peer_push.known.insert(peer.clone());
                let envelope = PushStatus {
                    session_id: session,
                    busy,
                }
                .envelope();
                push_out(&peer, envelope, cx);
            }
        }
    }

    /// A command accepted from a primary changed state: tells that primary (and only it) with a
    /// `peer.command.notice`, once per state, when the peer is still served. Best effort: the
    /// primary also asks `peer.command.status`, which stays the truth.
    pub(crate) fn peer_push_notice(&mut self, local_id: &str, cx: &mut Context<Self>) {
        let Some((peer, notice)) = self
            .roster
            .peer_commands
            .iter()
            .find(|c| c.proposal.id == local_id)
            .and_then(|c| {
                CommandNotice::from_state(&c.remote_id, &c.proposal.state)
                    .map(|notice| (c.peer_id.clone(), notice))
            })
        else {
            return;
        };
        if self.peer_push.notices.get(local_id) == Some(&notice) {
            return;
        }
        if self.peer_push.notices.len() >= 512 {
            self.peer_push.notices.clear();
        }
        self.peer_push
            .notices
            .insert(local_id.to_owned(), notice.clone());
        let Some(access) = current(cx) else {
            return;
        };
        if !access
            .pushable_ids()
            .iter()
            .any(|id| id.eq_ignore_ascii_case(&peer))
        {
            self.peer_push.limiter.forget_peer(&peer);
            self.peer_push.known.remove(&peer);
            return;
        }
        if !self.peer_push.limiter.offer_notice(&peer, self.peer_now()) {
            return;
        }
        self.peer_push.known.insert(peer.clone());
        push_out(&peer, notice.envelope(), cx);
    }
}

/// The names of the primary desktops, by server peer id, for the lists that show where a
/// command came from. Read once, so a list does not query the host per row.
pub(crate) struct SourceNames(Vec<(String, String)>);

impl SourceNames {
    /// The name of the peer row with this id, or a plain fallback for one that is gone.
    pub(crate) fn name_of(&self, peer_id: &str) -> String {
        self.0
            .iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(peer_id))
            .map(|(_, name)| name.clone())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "Another desktop".into())
    }
}

impl Monos {
    /// The names of the confirmed peer rows now (a revoked row falls back to a plain label).
    pub(crate) fn peer_source_names(&self, cx: &App) -> SourceNames {
        SourceNames(
            current(cx)
                .map(|access| {
                    access
                        .rows
                        .iter()
                        .filter_map(|row| {
                            Some((
                                row.server_device_id.clone()?,
                                monocode_core::mobile::web_link::session::clean_name(&row.name),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        )
    }
}
