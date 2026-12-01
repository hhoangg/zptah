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
use crate::runtime::locked;
use gpui::{App, Context, Global};
use monocode_core::mobile::{
    audit::{self, PeerEvent, PeerRecord},
    host::Device,
    peer_access::PeerDenylist,
    peer_link::executor::{self, ExecutorData, SendContext, SendDecision, SourceMono},
    peer_wire::{CommandSend, ProjectRef, Refusal, SendReply},
    policy::PeerFlags,
    web_link::attached_host,
};
use monocode_core::mono::{
    self,
    peer_commands::{self, RevokeSweep},
};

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
