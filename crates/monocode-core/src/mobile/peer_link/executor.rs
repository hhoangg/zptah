//! The executor's side of the desktop peers feature: the answers to `peer.roster`,
//! `peer.status`, `peer.command.send` and `peer.command.status`, computed from plain data.
//!
//! The app layer supplies the real roster and sessions through [`ExecutorData`] and applies the
//! side effects [`receive_send`] describes (store the record, enqueue the Mono's outbox, write the
//! audit line). Every answer is limited to the peer's selection, and every string that came from a
//! session, a project or a Mono goes through `strip_invisible` and `redact_secrets`
//! (`mono::browser::defense`) before it leaves this desktop. The executor treats the primary as an
//! untrusted caller that is allowed to ask: it never takes the primary's word for a session or a Mono.
use crate::mobile::host::Device;
use crate::mobile::peer_access::PeerDenylist;
use crate::mobile::peer_wire::{
    canonical_status, CommandSend, CommandStatus, CommandStatusRequest, DirectSend, Exchange,
    Hello, HelloResult, ProjectRef, ReadSessionRequest, ReadSessionResult, Refusal, RosterMono,
    RosterResult, SendReply, StartReply, StartSend, StatusRequest, StatusResult, StatusRow,
    MAX_PROJECTS_PER_MONO, MAX_ROSTER_MONOS, MAX_ROSTER_PROJECTS, MAX_SESSIONS_PER_MONO,
    MONO_NAME_MAX, PROJECT_ID_MAX, READ_EXCHANGES_MAX, READ_SESSION, READ_TEXT_MAX,
    START_TITLE_MAX, STATUS_DEFAULT, STATUS_MAX,
};
use crate::mobile::policy::{self, Code, Denial, PeerFlags};
use crate::mono::browser::defense;
use crate::mono::chief::{self, Proposal};
use crate::mono::files;
use crate::mono::peer_commands::{self, PeerCommand};
use crate::mono::Roster;
use serde_json::{json, Value};

/// A Mono of this desktop, as the executor's data source reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceMono {
    pub id: String,
    pub name: String,
    /// A short status word (`idle`, `busy`, ...), as the Mono's card shows it.
    pub status: String,
    pub projects: Vec<ProjectRef>,
    /// The sessions the Mono owns: a launch that is not dismissed.
    pub owned_sessions: Vec<i64>,
    /// The Mono's chat can take a message now.
    pub chat_available: bool,
}

/// A session of this desktop, as the executor's data source reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceSession {
    pub id: i64,
    pub title: String,
    pub project_id: String,
    pub project: String,
    pub branch: Option<String>,
    pub busy: bool,
    /// Unix milliseconds.
    pub updated_at: u64,
}

/// One finished exchange of a session as the data source reports it: the user's message and the
/// assistant's answer, raw (the executor cleans them in [`read_session`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceExchange {
    pub user: String,
    pub assistant: String,
}

/// A project of this desktop, as the executor's data source reports it (phase 5). `id` is the id
/// `peer.roster` lists (the phone catalog's project id); `path` is the folder it resolves to here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceProject {
    pub id: String,
    pub path: String,
    pub name: String,
}

/// The executor's data, read only. The real implementation reads the app's roster and store;
/// tests use [`StaticData`].
pub trait ExecutorData {
    fn monos(&self) -> Vec<SourceMono>;
    fn sessions(&self) -> Vec<SourceSession>;
    /// The last `limit` finished exchanges of session `session_id`, oldest first, raw text.
    /// Called only for a session [`session_visible`] already approved. The default is a source
    /// that holds no transcripts: `None`, which [`read_session`] answers as an empty list.
    fn exchanges(&self, _session_id: i64, _limit: usize) -> Option<Vec<SourceExchange>> {
        None
    }
    /// The project with this id and the folder it resolves to on this desktop, or `None` (the
    /// default, which refuses every start: default deny). A project id is never a path.
    fn project_path(&self, _id: &str) -> Option<SourceProject> {
        None
    }
}

/// An [`ExecutorData`] that is a plain value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StaticData {
    pub monos: Vec<SourceMono>,
    pub sessions: Vec<SourceSession>,
    pub projects: Vec<SourceProject>,
}

impl ExecutorData for StaticData {
    fn monos(&self) -> Vec<SourceMono> {
        self.monos.clone()
    }
    fn sessions(&self) -> Vec<SourceSession> {
        self.sessions.clone()
    }
    fn project_path(&self, id: &str) -> Option<SourceProject> {
        self.projects.iter().find(|p| p.id == id).cloned()
    }
}

const NAME_MAX: usize = 80;
const TITLE_MAX: usize = 200;

/// A string from a session, project or Mono as it may leave this desktop: invisible characters
/// stripped, secrets masked, on one line, clipped.
pub fn sanitize(text: &str, max: usize) -> String {
    let clean = defense::redact_secrets(&defense::strip_invisible(text));
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(max).collect()
}

fn listed(list: &[String], id: &str) -> bool {
    list.iter().any(|item| item == id)
}

/// The explicit selection of a peer row: `(projects, monos)`. A row without both is refused.
fn selection(row: &Device) -> Option<(&[String], &[String])> {
    Some((row.projects.as_deref()?, row.monos.as_deref()?))
}

/// The selected Monos of `row` that own `session`, when the session's project is selected too;
/// empty when the session is not visible. This is the one selection predicate of `peer.status`,
/// `peer.readSession` and the status pushes: a session is visible to a peer only when its project
/// is selected AND at least one selected Mono owns it.
fn visible_owners(
    projects: &[String],
    monos: &[String],
    all_monos: &[SourceMono],
    session: &SourceSession,
) -> Vec<String> {
    if !listed(projects, &session.project_id) {
        return Vec::new();
    }
    all_monos
        .iter()
        .filter(|m| listed(monos, &m.id) && m.owned_sessions.contains(&session.id))
        .map(|m| m.id.clone())
        .collect()
}

/// Whether `session` is visible to the peer `row` (see [`visible_owners`]). A row without both
/// selections sees nothing.
pub fn session_visible(row: &Device, session: &SourceSession, all_monos: &[SourceMono]) -> bool {
    selection(row).is_some_and(|(projects, monos)| {
        !visible_owners(projects, monos, all_monos, session).is_empty()
    })
}

/// Checks a call of the peer `row` before it runs: [`policy::authorize_peer`].
pub fn authorize(
    row: &Device,
    method: &str,
    params: &Value,
    flags: &PeerFlags,
) -> Result<(), Denial> {
    policy::authorize_peer(row, method, params, flags)
}

/// The answer of `peer.hello`.
pub fn hello(_request: &Hello, desktop_id: &str, name: &str, version: &str) -> HelloResult {
    HelloResult {
        proto: crate::mobile::peer_wire::PROTO,
        desktop_id: desktop_id.to_owned(),
        name: sanitize(name, NAME_MAX),
        version: version.to_owned(),
    }
}

/// The answer of `peer.roster`: the Monos inside the selection, with the projects inside it and
/// the sessions each owns inside it.
pub fn roster(data: &dyn ExecutorData, row: &Device, flags: &PeerFlags) -> RosterResult {
    let Some((projects, monos)) = selection(row) else {
        return RosterResult::default();
    };
    let can_command = policy::peer_command_allowed(row, flags).is_ok();
    let can_start = policy::peer_start_allowed(row, flags).is_ok();
    let sessions = data.sessions();
    let in_scope = |id: i64| {
        sessions
            .iter()
            .find(|s| s.id == id)
            .is_some_and(|s| listed(projects, &s.project_id))
    };
    let monos = data
        .monos()
        .into_iter()
        .filter(|m| listed(monos, &m.id))
        .take(MAX_ROSTER_MONOS)
        .map(|m| RosterMono {
            can_command: can_command && m.chat_available,
            can_start: can_start && m.chat_available,
            session_ids: m
                .owned_sessions
                .iter()
                .copied()
                .filter(|id| in_scope(*id))
                .take(MAX_SESSIONS_PER_MONO)
                .collect(),
            projects: m
                .projects
                .into_iter()
                .filter(|p| listed(projects, &p.id))
                .take(MAX_PROJECTS_PER_MONO)
                .map(|p| ProjectRef {
                    id: p.id,
                    name: sanitize(&p.name, NAME_MAX),
                })
                .collect(),
            name: sanitize(&m.name, NAME_MAX),
            status: canonical_status(&m.status).to_owned(),
            mono_id: m.id,
        })
        .collect();
    // Phase 5: what a start may name. Both lists stay empty for a peer that may not start, so
    // the primary learns nothing it cannot use.
    let all = data.monos();
    let can_create_mono = can_start
        && policy::peer_mono_create_allowed(row, flags).is_ok()
        && created_alive(row, &all) < peer_commands::MONO_CREATE_CAP;
    let shared_projects = if can_start {
        projects
            .iter()
            .filter_map(|id| data.project_path(id))
            .take(MAX_ROSTER_PROJECTS)
            .map(|p| ProjectRef {
                id: p.id,
                name: sanitize(&p.name, NAME_MAX),
            })
            .collect()
    } else {
        Vec::new()
    };
    RosterResult {
        monos,
        can_create_mono,
        projects: shared_projects,
        // Phase 6: only a peer that may send directly learns it can; others read false.
        can_direct: policy::peer_direct_allowed(row, flags).is_ok(),
    }
}

/// How many of the Monos created for `row` still exist on this desktop.
fn created_alive(row: &Device, monos: &[SourceMono]) -> usize {
    row.created_monos
        .iter()
        .filter(|id| monos.iter().any(|m| &m.id == *id))
        .count()
}

/// The answer of `peer.status` for a peer with no direct permission: [`status_with`] with every
/// flag off, so a session no selected Mono owns is not shown.
pub fn status(
    data: &dyn ExecutorData,
    row: &Device,
    request: &StatusRequest,
) -> Result<StatusResult, Refusal> {
    status_with(data, row, &PeerFlags::default(), request)
}

/// The answer of `peer.status`. A Mono or project outside the selection is refused, not
/// answered empty, so the primary cannot probe what exists. A session no selected Mono owns is not
/// shown, unless the row has direct permission ([`policy::peer_direct_allowed`]): then a session of
/// a selected project that NO Mono of this desktop owns (selected or not) is listed with `owners:
/// []`, which is what lets the primary propose a direct send. Without that grant the answer is
/// exactly what it was before direct sends existed.
pub fn status_with(
    data: &dyn ExecutorData,
    row: &Device,
    flags: &PeerFlags,
    request: &StatusRequest,
) -> Result<StatusResult, Refusal> {
    let direct = flags.enabled && policy::peer_direct_allowed(row, flags).is_ok();
    let (projects, monos) = selection(row).ok_or(Refusal::NotSelected)?;
    if request
        .mono_id
        .as_deref()
        .is_some_and(|m| !listed(monos, m))
    {
        return Err(Refusal::NotSelected);
    }
    if request
        .project
        .as_deref()
        .is_some_and(|p| !listed(projects, p))
    {
        return Err(Refusal::NotSelected);
    }
    let limit = request.limit.unwrap_or(STATUS_DEFAULT).clamp(1, STATUS_MAX);
    let all_monos = data.monos();
    let mut rows: Vec<StatusRow> = data
        .sessions()
        .into_iter()
        .filter(|s| listed(projects, &s.project_id))
        .filter(|s| request.project.as_deref().is_none_or(|p| s.project_id == p))
        .filter_map(|s| {
            // Owners are the selected Monos that own the session; a session none of them owns is
            // not shown.
            let owners = visible_owners(projects, monos, &all_monos, &s);
            if owners.is_empty() {
                // Unowned by every selected Mono. Shown only to a peer that may send directly,
                // and only when no Mono at all (selected or not) owns it.
                let owned_by_any = all_monos.iter().any(|m| m.owned_sessions.contains(&s.id));
                if !direct || owned_by_any || request.mono_id.is_some() {
                    return None;
                }
            }
            if request
                .mono_id
                .as_deref()
                .is_some_and(|m| !owners.iter().any(|o| o == m))
            {
                return None;
            }
            Some(StatusRow {
                session_id: s.id,
                title: sanitize(&s.title, TITLE_MAX),
                project: sanitize(&s.project, NAME_MAX),
                branch: s
                    .branch
                    .map(|b| sanitize(&b, NAME_MAX))
                    .filter(|b| !b.is_empty()),
                busy: s.busy,
                updated_at: s.updated_at,
                owners,
            })
        })
        .collect();
    rows.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then(a.session_id.cmp(&b.session_id))
    });
    let cut = rows.len() > limit;
    rows.truncate(limit);
    Ok(StatusResult { rows, cut })
}

/// The answer of `peer.readSession`: the last [`READ_EXCHANGES_MAX`] exchanges of one session,
/// each text cleaned with [`sanitize`] and capped at [`READ_TEXT_MAX`] characters. Allowed only
/// when the row has the `read_sessions` grant and the session is visible to the peer by the same
/// predicate as `peer.status` ([`session_visible`]). A session that does not exist and one that
/// is outside the selection are the same denial (`not_selected`), so the primary cannot probe
/// what exists; a missing grant is a different, explicit denial (`disabled`, "Session reads are
/// off for this desktop").
pub fn read_session(
    data: &dyn ExecutorData,
    row: &Device,
    flags: &PeerFlags,
    request: &ReadSessionRequest,
) -> Result<ReadSessionResult, Denial> {
    policy::authorize_peer(row, READ_SESSION, &json!({}), flags)?;
    let not_selected = || Denial::new(Code::NotSelected);
    let all_monos = data.monos();
    let session = data
        .sessions()
        .into_iter()
        .find(|s| s.id == request.session_id)
        .filter(|s| session_visible(row, s, &all_monos))
        .ok_or_else(not_selected)?;
    let mut raw = data
        .exchanges(session.id, READ_EXCHANGES_MAX)
        .unwrap_or_default();
    let extra = raw.len().saturating_sub(READ_EXCHANGES_MAX);
    raw.drain(..extra);
    Ok(ReadSessionResult {
        session_id: session.id,
        title: sanitize(&session.title, TITLE_MAX),
        project: sanitize(&session.project, NAME_MAX),
        exchanges: raw
            .into_iter()
            .map(|e| Exchange {
                user: sanitize(&e.user, READ_TEXT_MAX),
                assistant: sanitize(&e.assistant, READ_TEXT_MAX),
            })
            .collect(),
    })
}

/// The server peer ids of the peers a status push about `session_id` may go to: confirmed rows
/// of kind `Peer` (any permission) that are not on the deny list, while the feature is on, and
/// whose selection shows the session ([`session_visible`]). Pending, revoked and denied peers
/// and sessions outside the selection are never listed. Feed each id to a
/// [`PushLimiter`](crate::mobile::peer_push::PushLimiter) before sending.
pub fn push_targets(
    data: &dyn ExecutorData,
    rows: &[Device],
    flags: &PeerFlags,
    deny: &PeerDenylist,
    session_id: i64,
) -> Vec<String> {
    if !flags.enabled {
        return Vec::new();
    }
    let all_monos = data.monos();
    let Some(session) = data.sessions().into_iter().find(|s| s.id == session_id) else {
        return Vec::new();
    };
    rows.iter()
        .filter(|row| row.kind == crate::mobile::policy::DeviceKind::Peer)
        .filter(|row| !deny.contains(&row.fingerprint))
        .filter(|row| session_visible(row, &session, &all_monos))
        .filter_map(|row| row.server_device_id.clone())
        .collect()
}

/// The answer of `peer.command.status`: the state of the peer's own record, or `notFound`. Only
/// the records of `peer_id` are visible to it.
pub fn command_status(
    commands: &[PeerCommand],
    peer_id: &str,
    request: &CommandStatusRequest,
) -> CommandStatus {
    peer_commands::find_by_remote(commands, peer_id, &request.proposal_id)
        .map(|c| CommandStatus::from_state(&c.proposal.state))
        .unwrap_or_else(CommandStatus::not_found)
}

/// What the executor does with a `peer.command.send`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendDecision {
    /// The command was seen before: answer with the first answer and do nothing.
    Replay(SendReply),
    /// Refused. Not stored. The app layer audits the refusal with the reason.
    Refused(Refusal),
    /// Accepted. The app layer stores the record (after `trim_peer_commands`), enqueues
    /// [`message_text`] to the owning Mono's outbox under `proposal.outbox_id`, writes the audit line
    /// and answers `queuedAtMono`.
    Accept(Box<PeerCommand>),
}

impl SendDecision {
    /// The wire answer for this decision.
    pub fn reply(&self) -> SendReply {
        match self {
            Self::Replay(reply) => reply.clone(),
            Self::Refused(reason) => SendReply::refused(*reason),
            Self::Accept(_) => SendReply::QueuedAtMono,
        }
    }
}

/// What [`receive_send`] needs from the app.
pub struct SendContext<'a> {
    /// This machine's clock, unix milliseconds.
    pub now_ms: u64,
    /// The peer's current row (looked up by the relay device id of the caller).
    pub row: Option<&'a Device>,
    pub flags: &'a PeerFlags,
    pub deny: &'a PeerDenylist,
    /// The id the Mono's outbox entry will have.
    pub outbox_id: &'a str,
}

/// Validates a `peer.command.send` and produces the record to store. Order: the request is well
/// formed; the peer is admitted (feature on, not denied, `control`, both accept toggles); the clock
/// window; a replay of `(peer, proposalId)` returns the first answer; the rate cap of 20 in 10
/// minutes counted on this executor's own records; then the Mono and the session must be inside
/// the selection and available. The primary's description of the session is never used: the title
/// and project come from this desktop's data.
pub fn receive_send(
    ctx: &SendContext,
    roster: &Roster,
    data: &dyn ExecutorData,
    request: &CommandSend,
) -> SendDecision {
    match decide_send(ctx, roster, data, request) {
        Ok(decision) => decision,
        Err(reason) => SendDecision::Refused(reason),
    }
}

fn decide_send(
    ctx: &SendContext,
    roster: &Roster,
    data: &dyn ExecutorData,
    request: &CommandSend,
) -> Result<SendDecision, Refusal> {
    if !chief::valid_proposal_id(&request.proposal_id) || !files::valid_id(&request.mono_id) {
        return Err(Refusal::Invalid);
    }
    let instruction =
        chief::clean_instruction(&request.instruction).map_err(|_| Refusal::Invalid)?;
    peer_commands::peer_admission(ctx.row, ctx.flags, ctx.deny)?;
    let row = ctx.row.ok_or(Refusal::Revoked)?;
    let peer_id = row.server_device_id.as_deref().ok_or(Refusal::Revoked)?;
    peer_commands::check_clock(request.created_at, ctx.now_ms)?;
    if let Some(found) =
        peer_commands::find_by_remote(&roster.peer_commands, peer_id, &request.proposal_id)
    {
        // The record may have moved on since the first answer (a revoke sweep or a failed
        // delivery), so a replay reports where it is now, not always "queued".
        return Ok(SendDecision::Replay(SendReply::from_state(
            &found.proposal.state,
        )));
    }
    peer_commands::check_rate(&roster.peer_commands, peer_id, ctx.now_ms)?;
    let (projects, monos) = selection(row).ok_or(Refusal::NotSelected)?;
    if !listed(monos, &request.mono_id) {
        return Err(Refusal::NotSelected);
    }
    let mono = data
        .monos()
        .into_iter()
        .find(|m| m.id == request.mono_id)
        .ok_or(Refusal::UnknownMono)?;
    if !mono.owned_sessions.contains(&request.session_id) {
        return Err(Refusal::UnknownSession);
    }
    let session = data
        .sessions()
        .into_iter()
        .find(|s| s.id == request.session_id)
        .ok_or(Refusal::UnknownSession)?;
    if !listed(projects, &session.project_id) {
        return Err(Refusal::NotSelected);
    }
    if !mono.chat_available {
        return Err(Refusal::Unavailable);
    }
    let command = peer_commands::accepted(
        roster,
        peer_id,
        &request.proposal_id,
        ctx.now_ms,
        &mono.id,
        session.id,
        &sanitize(&session.title, TITLE_MAX),
        &sanitize(&session.project, NAME_MAX),
        session
            .branch
            .map(|b| sanitize(&b, NAME_MAX))
            .filter(|b| !b.is_empty()),
        &instruction,
        ctx.outbox_id,
    )
    .map_err(|_| Refusal::Invalid)?;
    Ok(SendDecision::Accept(Box::new(command)))
}

// ---- peer.start (phase 5) ----

/// Where an accepted start goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartTarget {
    /// An existing Mono of this desktop, inside the peer's selection and covering the project.
    Existing { mono_id: String },
    /// A Mono this desktop creates for the peer: covers exactly the one project, default
    /// settings, `name` already sanitized. The app creates it, then asks the host to add it to
    /// the peer's selection ([`crate::mobile::host::MobileHost::peer_grant_created_mono`]), and
    /// only then builds the record with [`StartPlan::command`].
    Create { name: String },
}

/// Everything the app needs to carry out an accepted start. Built from this desktop's own data:
/// `project_path` and `project_name` are the executor's, never text the primary sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartPlan {
    pub peer_id: String,
    pub remote_id: String,
    pub now_ms: u64,
    pub project_id: String,
    pub project_path: String,
    pub project_name: String,
    pub title: Option<String>,
    pub instruction: String,
    pub target: StartTarget,
}

impl StartPlan {
    /// The record to store once the Mono `mono_id` exists (the planned one, or the one just
    /// created), under a fresh local proposal id and `outbox_id`.
    pub fn command(
        &self,
        roster: &Roster,
        mono_id: &str,
        outbox_id: &str,
    ) -> Result<PeerCommand, String> {
        peer_commands::accepted_start(
            roster,
            &self.peer_id,
            &self.remote_id,
            self.now_ms,
            mono_id,
            &self.project_path,
            &self.project_name,
            self.title.clone(),
            &self.instruction,
            outbox_id,
        )
    }
}

/// What the executor does with a `peer.start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartDecision {
    /// The start was seen before: answer with the first answer and do nothing.
    Replay(StartReply),
    /// Refused. Not stored. The app layer audits the refusal with the reason.
    Refused(Refusal),
    /// Accepted. The app layer carries the plan out (creating the Mono first when asked).
    Accept(Box<StartPlan>),
}

impl StartDecision {
    /// The wire answer for a decision that needs no more work (an accepted start is answered by
    /// the app once the Mono is known).
    pub fn reply(&self) -> Option<StartReply> {
        match self {
            Self::Replay(reply) => Some(reply.clone()),
            Self::Refused(reason) => Some(StartReply::refused(*reason)),
            Self::Accept(_) => None,
        }
    }
}

/// Validates a `peer.start`. Order: the request is well formed (exactly one of `monoId` and
/// `createMono`; the reserved route id is never a Mono id); the peer is admitted for starts
/// (feature on, not denied, `control`, the executor's start switch and the row's `acceptStarts`);
/// the clock window; a replay of `(peer, proposalId)` returns the first answer; the rate cap
/// shared with commands (20 per peer per 10 minutes over every kind of record); then the project
/// must be in the selection and resolve to a folder on this desktop; an existing Mono must be in
/// the selection, cover the project and have an available chat; a Mono to create needs the row's
/// `acceptMonoCreate`, is capped at [`peer_commands::MONO_CREATE_CAP`] live Monos per peer, and its
/// name is sanitized.
pub fn receive_start(
    ctx: &SendContext,
    roster: &Roster,
    data: &dyn ExecutorData,
    request: &StartSend,
) -> StartDecision {
    match decide_start(ctx, roster, data, request) {
        Ok(decision) => decision,
        Err(reason) => StartDecision::Refused(reason),
    }
}

fn decide_start(
    ctx: &SendContext,
    roster: &Roster,
    data: &dyn ExecutorData,
    request: &StartSend,
) -> Result<StartDecision, Refusal> {
    let plain_project = |id: &str| {
        !id.is_empty()
            && id.len() <= PROJECT_ID_MAX
            && !id.chars().any(|c| c.is_control() || c.is_whitespace())
    };
    if !chief::valid_proposal_id(&request.proposal_id) || !plain_project(&request.project) {
        return Err(Refusal::Invalid);
    }
    // Exactly one way to name the Mono. A named id must be a plain Mono id, which excludes the
    // reserved route id `*new`.
    match (&request.mono_id, &request.create_mono) {
        (Some(id), None) if files::valid_id(id) && !chief::is_reserved_mono_id(id) => {}
        (None, Some(_)) => {}
        _ => return Err(Refusal::Invalid),
    }
    let instruction =
        chief::clean_instruction(&request.instruction).map_err(|_| Refusal::Invalid)?;
    peer_commands::start_admission(ctx.row, ctx.flags, ctx.deny)?;
    let row = ctx.row.ok_or(Refusal::Revoked)?;
    let peer_id = row.server_device_id.as_deref().ok_or(Refusal::Revoked)?;
    peer_commands::check_clock(request.created_at, ctx.now_ms)?;
    if let Some(stored) =
        peer_commands::find_by_remote(&roster.peer_commands, peer_id, &request.proposal_id)
    {
        // The same id seen before: the first answer, with the Mono it went through. A command
        // that used the id is not a start, so the id is refused instead of answered.
        return match (&stored.proposal.kind, stored.proposal.route.local_mono()) {
            (chief::ProposalKind::Start { .. }, Some(mono)) => {
                Ok(StartDecision::Replay(StartReply::queued(mono)))
            }
            _ => Err(Refusal::Invalid),
        };
    }
    peer_commands::check_rate(&roster.peer_commands, peer_id, ctx.now_ms)?;
    let (projects, monos) = selection(row).ok_or(Refusal::NotSelected)?;
    if !listed(projects, &request.project) {
        return Err(Refusal::NotSelected);
    }
    let project = data
        .project_path(&request.project)
        .ok_or(Refusal::UnknownProject)?;
    let title = request
        .title
        .as_deref()
        .map(|t| sanitize(t, START_TITLE_MAX))
        .filter(|t| !t.is_empty());
    let all = data.monos();
    let target = match (&request.mono_id, &request.create_mono) {
        (Some(mono_id), _) => {
            if !listed(monos, mono_id) {
                return Err(Refusal::NotSelected);
            }
            let mono = all
                .iter()
                .find(|m| &m.id == mono_id)
                .ok_or(Refusal::UnknownMono)?;
            if !mono.projects.iter().any(|p| p.id == request.project) {
                return Err(Refusal::NotSelected);
            }
            if !mono.chat_available {
                return Err(Refusal::Unavailable);
            }
            StartTarget::Existing {
                mono_id: mono_id.clone(),
            }
        }
        (None, Some(_)) => {
            policy::peer_mono_create_allowed(row, ctx.flags).map_err(|_| Refusal::CreateOff)?;
            if created_alive(row, &all) >= peer_commands::MONO_CREATE_CAP {
                return Err(Refusal::MonoCap);
            }
            // The name is this desktop's own project name, never text the primary sent: the
            // name enters the Mono's instructions on every turn and outlives a revoke.
            StartTarget::Create {
                name: sanitize(&project.name, MONO_NAME_MAX),
            }
        }
        (None, None) => return Err(Refusal::Invalid),
    };
    Ok(StartDecision::Accept(Box::new(StartPlan {
        peer_id: peer_id.to_owned(),
        remote_id: request.proposal_id.clone(),
        now_ms: ctx.now_ms,
        project_id: project.id,
        project_path: project.path,
        project_name: sanitize(&project.name, NAME_MAX),
        title,
        instruction,
        target,
    })))
}

// ---- peer.direct.send (phase 6) ----

/// Everything the app needs to deliver an accepted direct send. Built from this desktop's own
/// data: the title, project and branch are the executor's, never text the primary sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectPlan {
    pub peer_id: String,
    pub remote_id: String,
    pub now_ms: u64,
    pub session_id: i64,
    pub session_title: String,
    /// The project's name as this desktop shows it.
    pub project: String,
    /// The project's id as `peer.roster` lists it: what the row's selection names.
    pub project_id: String,
    pub branch: Option<String>,
    pub instruction: String,
}

impl DirectPlan {
    /// The record to keep once the text is in the session, under a fresh local proposal id. It is
    /// returned waiting for the delivery: the app confirms it with `Proposal::confirm_direct`.
    pub fn command(&self, roster: &Roster) -> Result<PeerCommand, String> {
        peer_commands::accepted_direct(
            roster,
            &self.peer_id,
            &self.remote_id,
            self.now_ms,
            self.session_id,
            &self.session_title,
            &self.project,
            &self.project_id,
            self.branch.clone(),
            &self.instruction,
        )
    }
}

/// What the executor does with a `peer.direct.send`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectDecision {
    /// The send was seen before: answer with the first answer and do nothing.
    Replay(SendReply),
    /// Refused. Not stored. The app layer audits the refusal with the reason.
    Refused(Refusal),
    /// Accepted by the pure rules. The app still checks the session is a plain session and
    /// checks the peer's admission again right before it delivers the text.
    Accept(Box<DirectPlan>),
}

impl DirectDecision {
    /// The wire answer for a decision that needs no more work (an accepted send is answered by
    /// the app once the text is in the session).
    pub fn reply(&self) -> Option<SendReply> {
        match self {
            Self::Replay(reply) => Some(reply.clone()),
            Self::Refused(reason) => Some(SendReply::refused(*reason)),
            Self::Accept(_) => None,
        }
    }
}

/// Validates a `peer.direct.send`. Order: the request is well formed; the peer is admitted for
/// direct sends (feature on, not denied, `control`, the executor's direct switch and the row's
/// `acceptDirect`, independent of commands and starts); the clock window; a replay of
/// `(peer, proposalId)` returns the first answer (an id that belongs to another kind of record is
/// `invalid`); the rate cap shared with commands and starts (20 per peer per 10 minutes over every
/// kind); then the session must exist on this desktop and its project must be in the row's
/// selection (a session that does not exist and one outside the selection are both `unknownSession`,
/// so the peer cannot probe for sessions it was not shown), and NO Mono of this desktop may own it
/// (selected or not: a session a Mono owns is never reachable directly, that Mono must be the
/// voice). The Mono selection plays no part. The app layer adds the checks only it can make
/// (archived, the Chief's chat, a Mono's chat, a habit run, a workflow, a worker) and checks the
/// admission again right before delivery.
pub fn receive_direct(
    ctx: &SendContext,
    roster: &Roster,
    data: &dyn ExecutorData,
    request: &DirectSend,
) -> DirectDecision {
    match decide_direct(ctx, roster, data, request) {
        Ok(decision) => decision,
        Err(reason) => DirectDecision::Refused(reason),
    }
}

fn decide_direct(
    ctx: &SendContext,
    roster: &Roster,
    data: &dyn ExecutorData,
    request: &DirectSend,
) -> Result<DirectDecision, Refusal> {
    if !chief::valid_proposal_id(&request.proposal_id) || request.session_id <= 0 {
        return Err(Refusal::Invalid);
    }
    let instruction =
        chief::clean_instruction(&request.instruction).map_err(|_| Refusal::Invalid)?;
    peer_commands::direct_admission(ctx.row, ctx.flags, ctx.deny)?;
    let row = ctx.row.ok_or(Refusal::Revoked)?;
    let peer_id = row.server_device_id.as_deref().ok_or(Refusal::Revoked)?;
    peer_commands::check_clock(request.created_at, ctx.now_ms)?;
    if let Some(stored) =
        peer_commands::find_by_remote(&roster.peer_commands, peer_id, &request.proposal_id)
    {
        return if stored.is_direct() {
            Ok(DirectDecision::Replay(SendReply::QueuedAtMono))
        } else {
            Err(Refusal::Invalid)
        };
    }
    peer_commands::check_rate(&roster.peer_commands, peer_id, ctx.now_ms)?;
    let (projects, selected_monos) = selection(row).ok_or(Refusal::UnknownSession)?;
    let session = data
        .sessions()
        .into_iter()
        .find(|s| s.id == request.session_id)
        .filter(|s| listed(projects, &s.project_id))
        .ok_or(Refusal::UnknownSession)?;
    let owners: Vec<SourceMono> = data
        .monos()
        .into_iter()
        .filter(|m| m.owned_sessions.contains(&session.id))
        .collect();
    if !owners.is_empty() {
        // Never reachable directly. A session a selected Mono owns is one the peer was shown, so
        // it learns why; one owned only by Monos outside the selection was never shown to it and
        // answers like a missing session, so the peer cannot probe for it.
        return Err(if owners.iter().any(|m| listed(selected_monos, &m.id)) {
            Refusal::Owned
        } else {
            Refusal::UnknownSession
        });
    }
    Ok(DirectDecision::Accept(Box::new(DirectPlan {
        peer_id: peer_id.to_owned(),
        remote_id: request.proposal_id.clone(),
        now_ms: ctx.now_ms,
        session_id: session.id,
        session_title: sanitize(&session.title, TITLE_MAX),
        project: sanitize(&session.project, NAME_MAX),
        project_id: session.project_id,
        branch: session
            .branch
            .map(|b| sanitize(&b, NAME_MAX))
            .filter(|b| !b.is_empty()),
        instruction,
    })))
}

/// The text delivered to the session for an accepted direct send: the source line "From <primary
/// name>, confirmed by the owner there" (one clean line), a blank line, then the confirmed
/// instruction unchanged.
pub fn direct_message_text(proposal: &Proposal, primary_name: &str) -> String {
    chief::direct_text_from(proposal, &chief::source_line(primary_name))
}

/// The internal message the owning Mono receives for an accepted start: the usual start message
/// with the source line "From <primary name>, confirmed by the owner there".
pub fn start_message_text(proposal: &Proposal, primary_name: &str) -> String {
    chief::start_text_from(proposal, Some(&chief::source_line(primary_name)))
}

/// The internal message the owning Mono receives for an accepted command: the usual command
/// message with the source line "From <primary name>, confirmed by the owner there".
pub fn message_text(proposal: &Proposal, primary_name: &str) -> String {
    chief::command_text_from(proposal, Some(&chief::source_line(primary_name)))
}

/// The envelope of an answer on the peer link: `{"rid", "ok": true, "result"}` or
/// `{"rid", "ok": false, "error", "code"}`, the same shape the web link uses.
pub fn reply_envelope(rid: &Value, result: Result<Value, Denial>) -> Value {
    match result {
        Ok(value) => json!({"rid": rid, "ok": true, "result": value}),
        Err(denial) => json!({
            "rid": rid,
            "ok": false,
            "error": denial.error,
            "code": denial.code.as_str(),
        }),
    }
}
