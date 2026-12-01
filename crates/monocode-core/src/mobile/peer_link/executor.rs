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
    canonical_status, CommandSend, CommandStatus, CommandStatusRequest, Hello, HelloResult,
    ProjectRef, Refusal, RosterMono, RosterResult, SendReply, StatusRequest, StatusResult,
    StatusRow, MAX_PROJECTS_PER_MONO, MAX_ROSTER_MONOS, MAX_SESSIONS_PER_MONO, STATUS_DEFAULT,
    STATUS_MAX,
};
use crate::mobile::policy::{self, Denial, PeerFlags};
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

/// The executor's data, read only. The real implementation reads the app's roster and store;
/// tests use [`StaticData`].
pub trait ExecutorData {
    fn monos(&self) -> Vec<SourceMono>;
    fn sessions(&self) -> Vec<SourceSession>;
}

/// An [`ExecutorData`] that is a plain value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StaticData {
    pub monos: Vec<SourceMono>,
    pub sessions: Vec<SourceSession>,
}

impl ExecutorData for StaticData {
    fn monos(&self) -> Vec<SourceMono> {
        self.monos.clone()
    }
    fn sessions(&self) -> Vec<SourceSession> {
        self.sessions.clone()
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
    RosterResult { monos }
}

/// The answer of `peer.status`. A Mono or project outside the selection is refused, not
/// answered empty, so the primary cannot probe what exists.
pub fn status(
    data: &dyn ExecutorData,
    row: &Device,
    request: &StatusRequest,
) -> Result<StatusResult, Refusal> {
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
            let owners: Vec<String> = all_monos
                .iter()
                .filter(|m| listed(monos, &m.id) && m.owned_sessions.contains(&s.id))
                .map(|m| m.id.clone())
                .collect();
            if owners.is_empty() {
                return None;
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
