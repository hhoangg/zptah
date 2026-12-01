//! The commands an executor desktop accepted from a primary desktop (the desktop peers
//! feature). They live in `Roster.peer_commands`, a sibling of `Roster.chief`, so they exist
//! whether or not the executor has a Chief, and they never enter the Chief's proposal history.
//!
//! A [`PeerCommand`] wraps a [`Proposal`] (surface `Peer`, routed through a Mono of this
//! machine, already confirmed because the owner's click happened on the primary), so
//! [`chief::check_bound_send`] and the rules of the Monos apply unchanged. Everything here is
//! pure data and checks: the app layer applies the side effects (outbox, follow-ups, audit).
//!
//! This is not `peers.rs`, which is Mono-to-Mono messaging on one machine, and nothing here
//! imports it.
use super::chief::{self, Proposal, ProposalState, Route};
use super::Roster;
use crate::mobile::host::Device;
use crate::mobile::peer_access::PeerDenylist;
use crate::mobile::peer_wire::Refusal;
use crate::mobile::policy::{self, Code, DeviceKind, PeerFlags};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// The clock window on a command's `createdAt`, in milliseconds (10 minutes). A command created
/// further from the executor's clock than this is refused `clock`.
pub const CLOCK_WINDOW_MS: u64 = 10 * 60 * 1000;
/// The most `peer.command.send` calls one peer may make inside [`RATE_WINDOW_MS`].
pub const RATE_LIMIT: usize = 20;
/// The window of [`RATE_LIMIT`], in milliseconds (10 minutes).
pub const RATE_WINDOW_MS: u64 = 10 * 60 * 1000;
/// The most Monos the executor creates for one peer (counting only those that still exist).
pub const MONO_CREATE_CAP: usize = 3;
/// A record is kept until more than this many newer records of its peer exist (and at least
/// [`CLOCK_WINDOW_MS`] after it was received). Above [`RATE_LIMIT`], so a key inside the window
/// is never evicted by the cap.
pub const RETAIN_PER_PEER: usize = 50;

/// One command that arrived from a peer. Times are unix milliseconds on this machine's clock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerCommand {
    /// The peer row id (the relay device id of the primary).
    pub peer_id: String,
    /// The `proposalId` the primary used. Together with `peer_id` it is the idempotency key.
    /// The local proposal id (`proposal.id`) is fresh, so it can never collide with a local one.
    pub remote_id: String,
    pub received_at: u64,
    pub proposal: Proposal,
    /// Phase 6: the id of the project (as `peer.roster` lists it) a direct send was accepted for,
    /// so a later narrowing of the peer's project selection can end it. Set only on direct sends;
    /// a start keeps its project in the proposal's kind, a command is scoped by its Mono.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
}

impl PeerCommand {
    /// Whether this record is still in flight: it may yet be delivered, so it is never dropped.
    pub fn is_live(&self) -> bool {
        !self.proposal.state.is_terminal()
    }
    /// Whether this record is a start of new work (phase 5), not a command for a session.
    pub fn is_start(&self) -> bool {
        matches!(self.proposal.kind, chief::ProposalKind::Start { .. })
    }
    /// Whether this record is a direct send (phase 6): a text delivered straight to a session no
    /// Mono owned, with no Mono in between. Its route is [`Route::Direct`], which only ever
    /// appears on the executor's own record.
    pub fn is_direct(&self) -> bool {
        self.proposal.route == Route::Direct
    }
    /// Which permission this record needs.
    pub fn kind(&self) -> RecordKind {
        if self.is_direct() {
            RecordKind::Direct
        } else if self.is_start() {
            RecordKind::Start
        } else {
            RecordKind::Command
        }
    }
}

/// The three kinds of record, each under its own permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordKind {
    /// A command for a session through an owning Mono (`acceptCommands`).
    Command,
    /// A start of new work through a Mono (`acceptStarts`).
    Start,
    /// A text delivered straight to an unowned session (`acceptDirect`, phase 6).
    Direct,
}

/// Which kinds of record a sweep ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SweepKinds {
    pub commands: bool,
    pub starts: bool,
    pub directs: bool,
}

impl SweepKinds {
    pub const ALL: Self = Self {
        commands: true,
        starts: true,
        directs: true,
    };
    fn covers(self, kind: RecordKind) -> bool {
        match kind {
            RecordKind::Command => self.commands,
            RecordKind::Start => self.starts,
            RecordKind::Direct => self.directs,
        }
    }
}

// ---- Lookups ----

/// The record of `(peer_id, remote_id)`: the idempotency lookup.
pub fn find_by_remote<'a>(
    commands: &'a [PeerCommand],
    peer_id: &str,
    remote_id: &str,
) -> Option<&'a PeerCommand> {
    commands
        .iter()
        .find(|c| c.peer_id == peer_id && c.remote_id == remote_id)
}

/// The record with this local proposal id (what a Mono's `sessions.send` carries).
pub fn find_by_local<'a>(commands: &'a [PeerCommand], local_id: &str) -> Option<&'a PeerCommand> {
    commands.iter().find(|c| c.proposal.id == local_id)
}

pub fn find_by_local_mut<'a>(
    commands: &'a mut [PeerCommand],
    local_id: &str,
) -> Option<&'a mut PeerCommand> {
    commands.iter_mut().find(|c| c.proposal.id == local_id)
}

/// A proposal a bound `sessions.send` can name: one of the Chief's, or a peer command.
#[derive(Clone, Copy, Debug)]
pub enum BoundRef<'a> {
    Chief(&'a Proposal),
    Peer(&'a PeerCommand),
}

impl<'a> BoundRef<'a> {
    pub fn proposal(&self) -> &'a Proposal {
        match self {
            Self::Chief(p) => p,
            Self::Peer(c) => &c.proposal,
        }
    }
}

/// The proposal for a bound send, searching `Roster.chief` and then `Roster.peer_commands`, so
/// it works with the Chief off.
pub fn lookup_bound<'a>(roster: &'a Roster, local_id: &str) -> Option<BoundRef<'a>> {
    roster
        .chief
        .as_ref()
        .and_then(|chief| chief.proposal(local_id))
        .map(BoundRef::Chief)
        .or_else(|| find_by_local(&roster.peer_commands, local_id).map(BoundRef::Peer))
}

/// A proposal id not used by any record of the Chief or of the peer commands. The primary's id
/// is never reused locally: it has 32 random bits and could collide with a local `p_xxxxxxxx`.
pub fn fresh_local_id(roster: &Roster) -> String {
    loop {
        let id = chief::new_proposal_id();
        if lookup_bound(roster, &id).is_none() {
            return id;
        }
    }
}

// ---- Admission, clock, rate ----

/// Whether the peer behind `row` may be served right now: the feature is on, the row exists, is
/// a peer and is not on the deny list. This is the part of the admission that does not depend on
/// what the call is.
pub fn peer_present(
    row: Option<&Device>,
    flags: &PeerFlags,
    deny: &PeerDenylist,
) -> Result<(), Refusal> {
    if !flags.enabled {
        return Err(Refusal::Disabled);
    }
    match row {
        Some(row) if row.kind == DeviceKind::Peer && !deny.contains(&row.fingerprint) => Ok(()),
        _ => Err(Refusal::Revoked),
    }
}

/// The admission of a command: the peer is present ([`peer_present`]), has `control`, and both
/// the executor's toggle and the row's `acceptCommands` are on.
pub fn peer_admission(
    row: Option<&Device>,
    flags: &PeerFlags,
    deny: &PeerDenylist,
) -> Result<(), Refusal> {
    peer_present(row, flags, deny)?;
    let row = row.ok_or(Refusal::Revoked)?;
    policy::peer_command_allowed(row, flags).map_err(|denial| match denial.code {
        Code::ReadOnly => Refusal::ReadOnly,
        Code::Disabled => Refusal::NotAccepting,
        _ => Refusal::Revoked,
    })
}

/// The admission of a start (phase 5): the peer is present ([`peer_present`]), has `control`, and
/// both the executor's start switch and the row's `acceptStarts` are on. Independent of
/// [`peer_admission`]: commands being off does not stop a start and the other way round.
pub fn start_admission(
    row: Option<&Device>,
    flags: &PeerFlags,
    deny: &PeerDenylist,
) -> Result<(), Refusal> {
    peer_present(row, flags, deny)?;
    let row = row.ok_or(Refusal::Revoked)?;
    policy::peer_start_allowed(row, flags).map_err(|denial| match denial.code {
        Code::ReadOnly => Refusal::ReadOnly,
        Code::Disabled => Refusal::StartsOff,
        _ => Refusal::Revoked,
    })
}

/// The admission of a direct send (phase 6): the peer is present ([`peer_present`]), has
/// `control`, and both the executor's direct switch and the row's `acceptDirect` are on.
/// Independent of [`peer_admission`] and [`start_admission`].
pub fn direct_admission(
    row: Option<&Device>,
    flags: &PeerFlags,
    deny: &PeerDenylist,
) -> Result<(), Refusal> {
    peer_present(row, flags, deny)?;
    let row = row.ok_or(Refusal::Revoked)?;
    policy::peer_direct_allowed(row, flags).map_err(|denial| match denial.code {
        Code::ReadOnly => Refusal::ReadOnly,
        Code::Disabled => Refusal::DirectOff,
        _ => Refusal::Revoked,
    })
}

/// The admission that applies to this record: a direct send needs [`direct_admission`], a start
/// [`start_admission`], a command [`peer_admission`]. Used by the sweeps, so losing one permission ends only the records that
/// need it.
pub fn command_admitted(
    command: &PeerCommand,
    row: Option<&Device>,
    flags: &PeerFlags,
    deny: &PeerDenylist,
) -> bool {
    let admitted = match command.kind() {
        RecordKind::Direct => direct_admission(row, flags, deny),
        RecordKind::Start => start_admission(row, flags, deny),
        RecordKind::Command => peer_admission(row, flags, deny),
    };
    admitted.is_ok()
        && row.and_then(|r| r.server_device_id.as_deref()) == Some(command.peer_id.as_str())
}

/// Refuses a `createdAt` further than [`CLOCK_WINDOW_MS`] from `now_ms` (either way).
pub fn check_clock(created_at: u64, now_ms: u64) -> Result<(), Refusal> {
    if created_at.abs_diff(now_ms) > CLOCK_WINDOW_MS {
        return Err(Refusal::Clock);
    }
    Ok(())
}

/// How many commands `peer_id` sent inside the rate window ending at `now_ms`, counted on the
/// executor's own records.
pub fn recent_count(commands: &[PeerCommand], peer_id: &str, now_ms: u64) -> usize {
    commands
        .iter()
        .filter(|c| c.peer_id == peer_id && now_ms.saturating_sub(c.received_at) < RATE_WINDOW_MS)
        .count()
}

/// Refuses the command after [`RATE_LIMIT`] in the window: the 21st is refused `rate` and is not
/// stored.
pub fn check_rate(commands: &[PeerCommand], peer_id: &str, now_ms: u64) -> Result<(), Refusal> {
    if recent_count(commands, peer_id, now_ms) >= RATE_LIMIT {
        return Err(Refusal::Rate);
    }
    Ok(())
}

// ---- Retention ----

/// Drops records the executor no longer needs for idempotency. A record stays at least
/// [`CLOCK_WINDOW_MS`] after `received_at` and until more than [`RETAIN_PER_PEER`] newer
/// records of the same peer exist, and a record still in flight is never dropped. Records are
/// kept oldest first, so "newer" means later in the list.
pub fn trim_peer_commands(commands: &mut Vec<PeerCommand>, now_ms: u64) {
    loop {
        let victim = (0..commands.len()).find(|&i| {
            let c = &commands[i];
            let newer = commands[i + 1..]
                .iter()
                .filter(|other| other.peer_id == c.peer_id)
                .count();
            !c.is_live()
                && now_ms.saturating_sub(c.received_at) >= CLOCK_WINDOW_MS
                && newer > RETAIN_PER_PEER
        });
        match victim {
            Some(i) => {
                commands.remove(i);
            }
            None => return,
        }
    }
}

// ---- Load-time fix-up and the Mono's outbox ----

/// [`chief::fix_interrupted`] over peer commands: a `QueuedAtMono` command whose outbox entry is
/// gone becomes `Failed("interrupted")`. Returns how many changed.
pub fn fix_interrupted_peer(
    commands: &mut [PeerCommand],
    live_outbox_ids: &HashSet<String>,
) -> usize {
    commands
        .iter_mut()
        .map(|c| chief::fix_interrupted(std::slice::from_mut(&mut c.proposal), live_outbox_ids))
        .sum()
}

/// An outbox message can no longer be delivered: the peer command it carried failed. Returns the
/// local proposal id that changed.
pub fn peer_outbox_lost(
    commands: &mut [PeerCommand],
    outbox_id: &str,
    reason: &str,
) -> Option<String> {
    let command = commands.iter_mut().find(|c| {
        c.proposal.state == ProposalState::QueuedAtMono
            && c.proposal.outbox_id.as_deref() == Some(outbox_id)
    })?;
    command.proposal.fail(reason).ok()?;
    Some(command.proposal.id.clone())
}

/// A Mono was reset or deleted: the peer commands waiting at it fail. `only_gone` keeps those
/// whose message is still in its outbox (`still_queued`). Returns the local ids that changed.
pub fn peer_mono_lost(
    commands: &mut [PeerCommand],
    mono_id: &str,
    still_queued: &HashSet<String>,
    only_gone: bool,
    reason: &str,
) -> Vec<String> {
    let mut failed = Vec::new();
    for command in commands {
        let p = &mut command.proposal;
        let here = p.route.local_mono() == Some(mono_id);
        let queued = p
            .outbox_id
            .as_ref()
            .is_some_and(|id| still_queued.contains(id));
        if p.state == ProposalState::QueuedAtMono
            && here
            && !(only_gone && queued)
            && p.fail(reason).is_ok()
        {
            failed.push(p.id.clone());
        }
    }
    failed
}

// ---- The revoke sweep ----

/// What a revoke sweep asks the app layer to remove, and how many commands it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RevokeSweep {
    /// Outbox message ids of `QueuedAtMono` commands: remove them from their Mono's outbox so they
    /// are never delivered. `(mono id, outbox id)`.
    pub outbox: Vec<(String, String)>,
    /// Follow-up ids of `QueuedInSession` commands: remove them from the session's follow-up
    /// queue when they were not delivered yet, then report each with [`follow_up_swept`].
    pub follow_ups: Vec<String>,
    /// The local proposal ids moved to `Failed("revoked")` by the sweep itself (queued follow-ups
    /// are added through [`follow_up_swept`]).
    pub failed: Vec<String>,
}

/// The reason a swept command fails with.
pub const REVOKED_REASON: &str = "revoked";

fn sweep_one(command: &mut PeerCommand, out: &mut RevokeSweep) {
    let p = &mut command.proposal;
    match p.state {
        ProposalState::QueuedAtMono => {
            if let (Some(mono), Some(outbox)) = (p.route.local_mono(), p.outbox_id.as_ref()) {
                out.outbox.push((mono.to_owned(), outbox.clone()));
            }
        }
        ProposalState::QueuedInSession => {
            // Whether it is revoked depends on the removal succeeding: the app layer reports
            // it with [`follow_up_swept`]. A command the sweep cannot name an entry for has
            // nothing to remove and fails now.
            if let Some(follow_up) = &p.follow_up_id {
                out.follow_ups.push(follow_up.clone());
                return;
            }
        }
        // A command already sent is history, and a finished one has nothing to remove.
        _ => return,
    }
    if p.fail(REVOKED_REASON).is_ok() {
        out.failed.push(p.id.clone());
    }
}

/// The result of removing a swept follow-up entry. `removed`: the entry left the session's queue,
/// so the command never runs and fails as revoked. Otherwise the provider already took it (or it
/// was delivered), so the command is `Sent`, as the delivery follow-up would record it. Returns
/// the local proposal id and whether it failed, or `None` when no queued command carries
/// `follow_up`.
pub fn follow_up_swept(
    commands: &mut [PeerCommand],
    follow_up: &str,
    removed: bool,
) -> Option<(String, bool)> {
    let p = commands.iter_mut().map(|c| &mut c.proposal).find(|p| {
        p.state == ProposalState::QueuedInSession && p.follow_up_id.as_deref() == Some(follow_up)
    })?;
    let failed = if removed {
        p.fail(REVOKED_REASON).is_ok()
    } else {
        let _ = p.delivered();
        false
    };
    Some((p.id.clone(), failed))
}

/// Revoke sweep of one peer: every command of `peer_id` that is not finished moves to
/// `Failed("revoked")`, and the sweep lists the outbox and follow-up entries to remove. A command
/// already `Sent` is left as it is. Run on an executor revoke, on a server revoke seen through the
/// grants refresh, and with [`revoke_all`] when the feature is turned off.
pub fn peer_revoked(commands: &mut [PeerCommand], peer_id: &str) -> RevokeSweep {
    peer_revoked_kinds(commands, peer_id, SweepKinds::ALL)
}

/// The sweep of one peer limited to the kinds of record whose permission was lost: `commands`
/// sweeps the peer's commands for sessions, `starts` its starts of new work, `directs` (phase 6)
/// its direct sends. A peer that lost only `acceptStarts` keeps its commands and direct sends, and
/// so on.
pub fn peer_revoked_kinds(
    commands: &mut [PeerCommand],
    peer_id: &str,
    kinds: SweepKinds,
) -> RevokeSweep {
    peer_revoked_where(commands, peer_id, |c| kinds.covers(c.kind()))
}

/// The sweep of the records of `peer_id` that `pick` chooses: the per-record form the selection
/// narrowing uses (a record whose Mono or project left the row's selection).
pub fn peer_revoked_where(
    commands: &mut [PeerCommand],
    peer_id: &str,
    mut pick: impl FnMut(&PeerCommand) -> bool,
) -> RevokeSweep {
    let mut out = RevokeSweep::default();
    for command in commands
        .iter_mut()
        .filter(|c| c.peer_id == peer_id && pick(c))
    {
        sweep_one(command, &mut out);
    }
    out
}

/// Whether `command` (a live record of the peer behind `row`) is no longer inside the row's
/// selection: a command's Mono, a start's Mono and project, a direct send's project. The selection
/// can only narrow by the owner's Settings, and what was accepted under a wider one must not be
/// delivered under a narrower one. `start_project_id` maps a start's stored folder to the project
/// id the selection lists; an id it cannot map counts as outside (fail closed). A row without a
/// selection holds nothing.
pub fn outside_selection(
    command: &PeerCommand,
    row: &Device,
    start_project_id: impl Fn(&str) -> Option<String>,
) -> bool {
    let listed = |list: &Option<Vec<String>>, id: &str| {
        list.as_ref()
            .is_some_and(|list| list.iter().any(|item| item == id))
    };
    let mono_in = |mono: Option<&str>| mono.is_some_and(|id| listed(&row.monos, id));
    match command.kind() {
        RecordKind::Command => !mono_in(command.proposal.route.local_mono()),
        RecordKind::Start => {
            let project = match &command.proposal.kind {
                chief::ProposalKind::Start { project, .. } => start_project_id(project),
                chief::ProposalKind::Command => None,
            };
            !mono_in(command.proposal.route.local_mono())
                || !project.is_some_and(|id| listed(&row.projects, &id))
        }
        RecordKind::Direct => !command
            .project_id
            .as_deref()
            .is_some_and(|id| listed(&row.projects, id)),
    }
}

/// The sweep of every peer, for the feature switch.
pub fn revoke_all(commands: &mut [PeerCommand]) -> RevokeSweep {
    let mut out = RevokeSweep::default();
    for command in commands.iter_mut() {
        sweep_one(command, &mut out);
    }
    out
}

// ---- The bound send ----

/// Why a bound send of a peer command was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoundDenied {
    /// The peer is no longer admitted (revoked, feature off, lost `control` or `acceptCommands`).
    /// The caller fails the command with [`REVOKED_REASON`].
    Admission(Refusal),
    /// [`chief::check_bound_send`] refused it.
    Check(String),
}

/// The check on a `sessions.send` that carries the local id of a peer command: peer admission
/// first (`row` is the peer's current row, looked up by `command.peer_id`), then
/// [`chief::check_bound_send`].
pub fn check_peer_bound_send(
    command: &PeerCommand,
    row: Option<&Device>,
    flags: &PeerFlags,
    deny: &PeerDenylist,
    mono_id: &str,
    session_id: i64,
    prompt: &str,
) -> Result<(), BoundDenied> {
    peer_admission(row, flags, deny).map_err(BoundDenied::Admission)?;
    // The row must be the very peer that sent the command, not another peer's.
    if row.and_then(|r| r.server_device_id.as_deref()) != Some(command.peer_id.as_str()) {
        return Err(BoundDenied::Admission(Refusal::Revoked));
    }
    chief::check_bound_send(&command.proposal, mono_id, session_id, prompt)
        .map_err(BoundDenied::Check)
}

/// The check on a `sessions.start` that carries the local id of a peer start (phase 5): the
/// start admission first (`row` is the peer's current row, looked up by `command.peer_id`: the
/// feature on, off the deny list, still `control`, the executor's start switch and the row's
/// `acceptStarts` on), the Mono and the project must still be in the row's selection
/// (`project_id` is the id of the stored project path, computed by the caller), then
/// [`chief::check_bound_start`], which also requires `project` to be the stored path.
#[allow(clippy::too_many_arguments)]
pub fn check_peer_bound_start(
    command: &PeerCommand,
    row: Option<&Device>,
    flags: &PeerFlags,
    deny: &PeerDenylist,
    mono_id: &str,
    project: &str,
    project_id: &str,
    prompt: &str,
) -> Result<(), BoundDenied> {
    start_admission(row, flags, deny).map_err(BoundDenied::Admission)?;
    let row = row.ok_or(BoundDenied::Admission(Refusal::Revoked))?;
    if row.server_device_id.as_deref() != Some(command.peer_id.as_str()) {
        return Err(BoundDenied::Admission(Refusal::Revoked));
    }
    let listed = |list: &Option<Vec<String>>, id: &str| {
        list.as_ref()
            .is_some_and(|list| list.iter().any(|item| item == id))
    };
    if !listed(&row.monos, mono_id) || !listed(&row.projects, project_id) {
        return Err(BoundDenied::Admission(Refusal::NotSelected));
    }
    chief::check_bound_start(&command.proposal, mono_id, project, prompt)
        .map_err(BoundDenied::Check)
}

/// Builds the record of an accepted start (phase 5): a [`chief::ProposalKind::Start`] of surface
/// `Peer` through the local Mono `mono_id`, already confirmed (`QueuedAtMono` with `outbox_id`),
/// under a fresh local id. `project` is the executor's own path and `project_name` its name, never
/// text the primary sent.
#[allow(clippy::too_many_arguments)]
pub fn accepted_start(
    roster: &Roster,
    peer_id: &str,
    remote_id: &str,
    now_ms: u64,
    mono_id: &str,
    project: &str,
    project_name: &str,
    title: Option<String>,
    instruction: &str,
    outbox_id: &str,
) -> Result<PeerCommand, String> {
    let mut proposal = Proposal::new_start(
        now_ms,
        project,
        project_name,
        title,
        Route::local(mono_id),
        instruction,
        chief::Surface::Peer,
    )?;
    proposal.id = fresh_local_id(roster);
    proposal.confirm_via_mono(now_ms, outbox_id.to_owned())?;
    Ok(PeerCommand {
        peer_id: peer_id.to_owned(),
        remote_id: remote_id.to_owned(),
        received_at: now_ms,
        proposal,
        project_id: None,
    })
}

/// Adds a Mono the executor just created for `row` to the row's Mono selection and to its
/// `created_monos` (phase 5). The one place that widens a peer row, run only by the executor's own
/// code after it created the Mono: no peer request reaches it. It checks again that the peer is
/// present, has `control`, and that the executor's start switch, the row's `acceptStarts` and
/// `acceptMonoCreate` are all on, and that fewer than `max` of the Monos created for it still exist
/// (`alive` are the ids of the Monos in the roster). Nothing changes when it refuses.
pub fn grant_created_mono(
    row: &mut Device,
    flags: &PeerFlags,
    deny: &PeerDenylist,
    mono_id: &str,
    alive: &[String],
    max: usize,
) -> Result<(), String> {
    let refused = "That desktop may not have a Mono created";
    peer_present(Some(row), flags, deny).map_err(|_| refused.to_owned())?;
    policy::peer_mono_create_allowed(row, flags).map_err(|_| refused.to_owned())?;
    if mono_id.is_empty() || chief::is_reserved_mono_id(mono_id) {
        return Err(refused.into());
    }
    if created_alive(row, alive) >= max {
        return Err("That desktop already has the most Monos it may create".into());
    }
    if !row.created_monos.iter().any(|id| id == mono_id) {
        row.created_monos.push(mono_id.to_owned());
    }
    let monos = row.monos.get_or_insert_with(Vec::new);
    if !monos.iter().any(|id| id == mono_id) {
        monos.push(mono_id.to_owned());
    }
    Ok(())
}

/// How many of the Monos created for `row` still exist (`alive` are the ids in the roster).
pub fn created_alive(row: &Device, alive: &[String]) -> usize {
    row.created_monos
        .iter()
        .filter(|id| alive.contains(id))
        .count()
}

/// The fresh check right before a direct send is delivered to the session (phase 6): direct
/// admission with the peer's current row, flags and deny list, the row is the very peer that sent
/// it, and the session's project is still in the row's project selection. There is no Mono step in
/// a direct send, so this is the gate the Mono's bound send is for the other kinds.
pub fn check_peer_direct_delivery(
    peer_id: &str,
    row: Option<&Device>,
    flags: &PeerFlags,
    deny: &PeerDenylist,
    project_id: &str,
) -> Result<(), Refusal> {
    direct_admission(row, flags, deny)?;
    let row = row.ok_or(Refusal::Revoked)?;
    if row.server_device_id.as_deref() != Some(peer_id) {
        return Err(Refusal::Revoked);
    }
    let in_projects = row
        .projects
        .as_ref()
        .is_some_and(|list| list.iter().any(|item| item == project_id));
    if !in_projects {
        return Err(Refusal::NotSelected);
    }
    Ok(())
}

/// Builds the record of an accepted direct send (phase 6): a command proposal of surface `Peer`
/// with [`Route::Direct`] (the executor's own record: it delivers the text itself), under a fresh
/// local id. It is returned still waiting; the caller confirms it with
/// [`chief::Proposal::confirm_direct`] once the text is in the session (queued or sent), and only
/// then stores it. `project_id` is the id of the session's project on this desktop, kept for the
/// selection narrowing sweep.
#[allow(clippy::too_many_arguments)]
pub fn accepted_direct(
    roster: &Roster,
    peer_id: &str,
    remote_id: &str,
    now_ms: u64,
    session_id: i64,
    session_title: &str,
    project: &str,
    project_id: &str,
    branch: Option<String>,
    instruction: &str,
) -> Result<PeerCommand, String> {
    let mut proposal = Proposal::new(
        now_ms,
        session_id,
        session_title,
        project,
        branch,
        Route::Direct,
        instruction,
        chief::Surface::Peer,
    )?;
    proposal.id = fresh_local_id(roster);
    Ok(PeerCommand {
        peer_id: peer_id.to_owned(),
        remote_id: remote_id.to_owned(),
        received_at: now_ms,
        proposal,
        project_id: Some(project_id.to_owned()),
    })
}

/// Builds the record of an accepted command: a proposal of surface `Peer` through the local Mono
/// `mono_id`, already confirmed (`QueuedAtMono` with `outbox_id`), under a fresh local id.
#[allow(clippy::too_many_arguments)]
pub fn accepted(
    roster: &Roster,
    peer_id: &str,
    remote_id: &str,
    now_ms: u64,
    mono_id: &str,
    session_id: i64,
    session_title: &str,
    project: &str,
    branch: Option<String>,
    instruction: &str,
    outbox_id: &str,
) -> Result<PeerCommand, String> {
    let mut proposal = Proposal::new(
        now_ms,
        session_id,
        session_title,
        project,
        branch,
        Route::local(mono_id),
        instruction,
        chief::Surface::Peer,
    )?;
    proposal.id = fresh_local_id(roster);
    proposal.confirm_via_mono(now_ms, outbox_id.to_owned())?;
    Ok(PeerCommand {
        peer_id: peer_id.to_owned(),
        remote_id: remote_id.to_owned(),
        received_at: now_ms,
        proposal,
        project_id: None,
    })
}

#[cfg(test)]
mod tests;
