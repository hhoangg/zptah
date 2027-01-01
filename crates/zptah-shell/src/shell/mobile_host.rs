//! A paired phone browses and drives this workspace. The core host pairs and
//! serves devices; the shell answers their requests from its own state, through
//! the same paths as the sidebar, composer and Changes panel.
use super::*;
pub(super) use crate::mobile_catalog::project_id;
use crate::{
    accounts::Tone,
    mobile::{approvals, catalog as mobile_catalog, cloud, project, transcript as turns},
    notifications::delivery,
    pickers,
    transcript::emoji::MonoEmoji,
};
use gpui::{EntityId, Task};
use monocode_core::mobile::policy::Failure;
use monocode_core::{
    agent::{AccessMode, Settings, TurnInfo},
    mobile::{
        DeviceContext, DeviceKind, Event, MobileHost, Push, Request, WatchStart, audit,
        catalog::IDLE_MONO_SESSIONS, denylist::DenyList, folders, host::REPLY_WAIT, notify, policy,
        watch, web_link,
    },
    transcript::Row,
};
use serde_json::{Map, Value, json};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

/// How often the workspace a phone polls is refreshed while access is on.
const PUBLISH_INTERVAL: Duration = Duration::from_secs(3);
/// At most this often while a reply streams: about 20 frames a second.
const PUSH_INTERVAL: Duration = Duration::from_millis(50);
/// Turns a conversation opens on when the phone does not say.
const DEFAULT_TAIL: usize = 3;
const MAX_PAGE: usize = 100;
const READ_TURNS: usize = 30;
/// How long a Git action is waited for before answering `pending`; the phone then asks again with the same
/// ID. It ends well before the host gives up, or a slow action reads as "Desktop did not answer".
const GIT_ACTION_WAIT: Duration = Duration::from_secs(REPLY_WAIT.as_secs() - 5);
/// How long `accounts.usage` waits for readings in flight before it answers with the last ones.
const USAGE_WAIT: Duration = Duration::from_secs(10);
/// The same for Refresh: a setup-token check may take 15 s, and the answer must still leave before
/// the host gives up. A slower check goes on, and its reading is in the next plain `accounts.usage`.
const USAGE_REFRESH_WAIT: Duration = Duration::from_secs(REPLY_WAIT.as_secs() - 3);
const USAGE_POLL: Duration = Duration::from_millis(200);
const MAX_RECEIPTS: usize = 1000;
const MAX_GIT_JOBS: usize = 100;
/// How many answered approval requests are remembered (H-08).
const MAX_ANSWERED: usize = 512;
const MAX_ATTACHMENTS: usize = 10;
const MAX_MESSAGE: usize = 100_000;

#[derive(Default)]
pub(super) struct Mobile {
    host: Option<MobileHost>,
    /// Commands by device-scoped ID, so a phone's retry never runs one twice.
    receipts: HashMap<String, Receipt>,
    receipt_order: VecDeque<String>,
    /// Keys the digest that stands for a secret in a receipt's signature.
    secret_digest: std::hash::RandomState,
    /// Git actions can outlast a request; the phone asks again until done.
    git_jobs: HashMap<String, GitJob>,
    git_order: VecDeque<String>,
    /// Approval requests a remote device answered, oldest first: one answer
    /// per `(session, requestId)`, kept apart from what the desktop shows.
    answered: VecDeque<(i64, String)>,
    /// The same pairs, for lookup.
    answered_set: HashSet<(i64, String)>,
    /// Repeats of a Mono reset that is still running, answered with its result.
    joined: HashMap<String, Vec<Request>>,
    watches: HashMap<String, Watch>,
    push_scheduled: bool,
    publishing: bool,
    /// A publish was asked for while one ran: that one read the shell before the change, so another follows.
    republish: bool,
    /// Persisted session IDs, which stay stable for paired phones.
    ids: HashMap<i64, String>,
    /// Sessions whose current turn a phone started: their approvals,
    /// questions and finish are sent to it.
    started: HashSet<i64>,
    /// The last message of each Mono conversation not open here, by its
    /// session, with the update time it was read at: read again only once
    /// the conversation has changed.
    mono_previews: HashMap<i64, MonoPreview>,
    /// A web device's own runtimes of the visuals it taps (`visual.dispatch`), apart from the ones on screen here.
    visuals: crate::mobile::visual_remote::Remote,
    /// The Chief's `chief` field (its proposals with their live notes) as a watch frame carries
    /// it. Built outside a shell update, since the notes read the shell: see `refresh_chief_web`.
    chief_web: Option<Value>,
    /// Docker account removal plans a web device was shown and has yet to confirm.
    cloud_plans: Arc<Mutex<monocode_core::mobile::cloud_settings::PendingPlans>>,
    /// `host.health`: the sustained-usage count, the last reading and the calls waiting on one.
    health: HostHealth,
    /// How moves, stops and wake-sends ended after their call was answered.
    outcomes: outcomes::Outcomes,
}

#[derive(Default)]
struct HostHealth {
    tracker: monocode_core::host_health::Tracker,
    last: Option<monocode_core::host_health::Health>,
    measuring: bool,
    waiting: Vec<Request>,
}

#[derive(Clone)]
struct MonoPreview {
    updated_at: u64,
    text: Value,
}

/// What the catalog worked out for one quiet session, and what it depended on.
#[derive(Clone)]
pub(super) struct CatalogMemo {
    key: u64,
    project: String,
    summary: Session,
    cloud: Option<cloud::CardView>,
}

/// A hash of everything a quiet session's catalog entry is built from.
fn catalog_memo_key(summary: &Session, paths_key: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (
        paths_key,
        summary.id,
        &summary.title,
        &summary.provider,
        &summary.cwd,
    )
        .hash(&mut hasher);
    (
        &summary.provider_id,
        summary.has_messages,
        summary.updated_at,
        summary.archived,
        summary.pinned,
    )
        .hash(&mut hasher);
    if summary.work_item.is_some() {
        serde_json::to_string(&summary.work_item)
            .unwrap_or_default()
            .hash(&mut hasher);
    }
    hasher.finish()
}

/// The rail's projects as one number, the part of a memo's key they share.
fn paths_key(paths: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    paths.hash(&mut hasher);
    hasher.finish()
}

struct CatalogEntry {
    id: i64,
    project: String,
    summary: Session,
    live: Option<mobile_catalog::LiveSession>,
    /// Where the session runs, for web devices (None when it is not known).
    cloud: Option<cloud::CardView>,
}

type SavedMetadata = HashMap<i64, monocode_core::store::MobileSessionMetadata>;

impl CatalogEntry {
    /// The card devices get. None when the store has no id for the session.
    fn card(
        &self,
        ids: &HashMap<i64, String>,
        saved: &SavedMetadata,
        branches: &mut HashMap<String, String>,
    ) -> Option<Value> {
        let id = ids.get(&self.id)?;
        let metadata = mobile_catalog::metadata(
            saved.get(&self.id).unwrap_or(&Default::default()),
            self.live.as_ref(),
        );
        let branch = if !metadata.worktree_removed
            && metadata
                .branch
                .as_ref()
                .is_none_or(|branch| branch.is_empty())
        {
            let cwd = metadata.worktree_cwd.as_deref();
            mobile_catalog::checkout_branch(cwd.unwrap_or(&self.summary.cwd), branches)
        } else {
            String::new()
        };
        let mut card = mobile_catalog::session(
            &self.summary,
            id,
            &self.project,
            &metadata,
            self.live.as_ref(),
            &branch,
        );
        cloud::annotate_card(&mut card, self.cloud.as_ref());
        Some(card)
    }
}

/// A session a Mono started that the sidebar hides.
struct MonoStarted {
    entry: CatalogEntry,
    /// The Monos that list it, never empty.
    monos: Vec<String>,
    /// It runs now or waits for the user.
    at_work: bool,
}

impl MonoStarted {
    /// The session's card plus `monoId`.
    fn card(
        &self,
        ids: &HashMap<i64, String>,
        saved: &SavedMetadata,
        branches: &mut HashMap<String, String>,
    ) -> Option<Value> {
        let mut card = self.entry.card(ids, saved, branches)?;
        card["monoId"] = json!(self.monos[0]);
        // Several Monos: the host names one the device selected (`policy::filter_reply`).
        if self.monos.len() > 1 {
            card[policy::MONO_IDS] = json!(self.monos);
        }
        // A cloud or remote one may be at work with no open view to say so.
        if self.at_work && card.get("waiting").is_none() {
            card["busy"] = json!(true);
        }
        Some(card)
    }
}

/// Reads the ids devices know `sessions` by into `ids`, for those it does not hold yet.
fn persisted_ids(
    store: &monocode_core::store::Store,
    ids: &mut HashMap<i64, String>,
    sessions: impl Iterator<Item = i64>,
) {
    for id in sessions {
        if let std::collections::hash_map::Entry::Vacant(entry) = ids.entry(id)
            && let Ok(value) = store.persisted_session_id(id)
        {
            entry.insert(value);
        }
    }
}

enum Receipt {
    Pending(String),
    Done(String, Result<Value, Failure>),
}
struct GitJob {
    signature: String,
    result: Arc<Mutex<Option<Result<Value, Failure>>>>,
    /// Kept across reruns of this command ID, so none commits or pushes a second time.
    progress: Arc<Mutex<project::GitProgress>>,
    /// The phone was answered with the error, so asking again tries again.
    failure_heard: bool,
}

#[derive(Clone, PartialEq)]
enum Target {
    Session(i64),
    Mono(String),
    /// The Chief's chat, conversation id [`policy::CHIEF_CONVERSATION`]. It is not a session.
    Chief,
}

/// A conversation read from disk, reused until the session opens on desktop.
struct Saved {
    id: i64,
    settings: Settings,
    rows: Vec<Row>,
    harness: String,
    cwd: String,
    /// The store cursor for turns above `rows`: a long Mono loads only its
    /// newest page.
    history: Option<i64>,
    /// The Mono's name, so its saved turns are drawn as Mono turns, as they
    /// are once its chat opens, and keep their heights when it does.
    mono: Option<String>,
    /// The cards of the sessions the Mono started, as they stood on reading.
    launches: HashMap<i64, Value>,
    /// The Mono's emoji library and settings as they stood on reading.
    emoji: Option<MonoEmoji>,
    /// The commands the Chief relayed to the Mono, by stored proposal id.
    chief_relays: HashMap<String, Value>,
    /// Whether this is the Chief's own chat, the only one that draws proposal cards.
    chief: bool,
}

/// How an older page's turns are drawn, as the conversation's own are.
struct PageLook {
    emoji: Option<MonoEmoji>,
    mono: Option<String>,
    launches: HashMap<i64, Value>,
    chief_relays: HashMap<String, Value>,
    /// Whether this is the Chief's own chat, the only one that draws proposal cards.
    chief: bool,
    cwd: String,
    harness: String,
    model: Option<String>,
}

/// A read's answer, or the store page it still needs.
enum Read {
    Done(Value),
    /// The turns before the loaded rows, from the page at this cursor.
    Page(i64),
}

struct Watch {
    target: Target,
    tail: usize,
    /// The first turn the watch carries; the window grows from here.
    from: Option<String>,
    incremental: bool,
    /// Who is watching, for the hooks that differ by device.
    device: DeviceContext,
    baseline: Option<watch::Baseline>,
    saved: Option<Arc<Saved>>,
    loading: bool,
    observed: Option<EntityId>,
    _observers: Vec<Subscription>,
}

/// What a session's turns are built from, live or saved.
struct Snapshot<'a> {
    usage_limit: Value,
    rows: &'a [Row],
    turns: &'a HashMap<usize, TurnInfo>,
    cwd: &'a str,
    /// The folder the session runs in: its worktree when it has a live one, else `cwd`. A
    /// relative file link is read against it, as the desktop's own click does.
    exec_cwd: &'a str,
    harness: &'a str,
    model: Option<String>,
    busy: bool,
    waiting: Option<&'static str>,
    mono: Option<String>,
    pending: Vec<turns::Pending>,
    /// A Mono's launched sessions, as the phone's cards show them.
    launches: &'a HashMap<i64, Value>,
    /// The Mono's emoji library and settings, to resolve its pictures.
    emoji: Option<MonoEmoji>,
    /// The commands the Chief relayed to this Mono, by stored proposal id.
    chief_relays: &'a HashMap<String, Value>,
    /// Whether this is the Chief's own chat, the only one that draws proposal cards.
    chief: bool,
    /// The question the agent waits on, as the phone's card shows it; null
    /// for none, as always for a saved conversation.
    question: Value,
    /// The store cursor for turns above `rows`, which the phone pages in
    /// through `conversation.older`.
    history: Option<i64>,
}
impl Snapshot<'_> {
    fn source(&self) -> turns::Source<'_> {
        turns::Source {
            rows: self.rows,
            turns: self.turns,
            cwd: self.cwd,
            harness: self.harness,
            model_name: self.model.as_deref().map(|model| {
                pickers::cached_model_name(Kind::from_id(self.harness), Some(model)).to_string()
            }),
            busy: self.busy,
            waiting: self.waiting,
            mono: self.mono.as_deref(),
            pending: &self.pending,
            launches: self.launches,
            emoji: self.emoji.as_ref(),
            chief_relays: self.chief_relays,
            chief: self.chief,
        }
    }
}

/// `encodeURIComponent`, as paired phones already know projects by it.
/// A visual document's component tree, as its first render draws it.
fn visual_tree(body: &str) -> Result<Value, String> {
    use monocode_core::visual::{VisualDocument, VisualRuntime};
    let visual: VisualDocument = serde_json::from_str(body).map_err(|e| e.to_string())?;
    visual.validate()?;
    let tree = VisualRuntime::new(&visual.source)?.render()?;
    serde_json::to_value(tree).map_err(|e| e.to_string())
}

fn hex(color: u32) -> String {
    format!("#{:06x}", color & 0xff_ffff)
}
fn string(params: &Value, key: &str) -> Option<String> {
    params[key].as_str().map(str::to_owned)
}

/// Whether a Mono's launch card is shown to `device`: a phone never sees one for a session that
/// only web devices see (H2), and every device only the launches of its selected projects.
fn launch_shown(device: &DeviceContext, web_only: bool, project: &str) -> bool {
    !(device.kind == DeviceKind::Phone && web_only) && in_selection(&device.projects, project)
}

/// Whether a selection (None means everything) includes `id`.
pub(super) fn in_selection(selection: &Option<Vec<String>>, id: &str) -> bool {
    selection
        .as_ref()
        .is_none_or(|list| list.iter().any(|entry| entry == id))
}

/// What the audit line of a file read needs, kept until the read ended.
struct FileRead {
    device: DeviceContext,
    fingerprint: String,
    project: Option<String>,
    path: String,
    command_id: String,
}

impl FileRead {
    fn record(&self, result: &Result<Value, Failure>) {
        let outcome = match result {
            Ok(_) => audit::Outcome::Ok,
            Err(error) => {
                policy::code_of_failure(error).map_or(audit::Outcome::Error, audit::Outcome::Denied)
            }
        };
        audit::record_file_read_with(
            &self.device,
            &audit::FileRead {
                fingerprint: &self.fingerprint,
                project_id: self.project.as_deref(),
                path: &self.path,
                command_id: Some(&self.command_id),
                transport: self.device.kind.into(),
                outcome,
            },
        );
    }
}

/// What the audit line of a `chat.mentionedFile` call needs, kept until it ended.
struct MentionAudit {
    device: DeviceContext,
    fingerprint: String,
    conversation: String,
    path: String,
    asset: Option<String>,
    command_id: String,
}

impl MentionAudit {
    fn record(&self, result: &Result<Value, Failure>, path: &str, bytes: u64, rule: Option<&str>) {
        let outcome = match result {
            Ok(_) => audit::Outcome::Ok,
            Err(error) => {
                policy::code_of_failure(error).map_or(audit::Outcome::Error, audit::Outcome::Denied)
            }
        };
        audit::record_mentioned_file_with(
            &self.device,
            &audit::MentionedFile {
                fingerprint: &self.fingerprint,
                conversation_id: Some(&self.conversation),
                path,
                asset: self.asset.as_deref(),
                bytes,
                rule,
                command_id: Some(&self.command_id),
                transport: self.device.kind.into(),
                outcome,
            },
        );
    }

    fn record_call(&self, call: &monocode_core::mobile::mentioned_file::Call) {
        self.record(&call.result, &call.path, call.bytes, call.rule);
    }
}

/// What the audit line of a `file.prepare` call needs, kept until it ended.
struct TransferAudit {
    device: DeviceContext,
    fingerprint: String,
    conversation: Option<String>,
    command_id: String,
}

impl TransferAudit {
    fn record(&self, call: &monocode_core::mobile::mentioned_file::transfer::TransferCall) {
        audit::record_file_transfer_with(
            &self.device,
            &audit::FileTransfer {
                fingerprint: &self.fingerprint,
                conversation_id: self.conversation.as_deref(),
                path: &call.path,
                asset: call.asset.as_deref(),
                bytes: call.bytes,
                outside_projects: call.outside_projects,
                reused: call.reused,
                rule: call.rule,
                command_id: Some(&self.command_id),
                transport: self.device.kind.into(),
                outcome: call.outcome(),
            },
        );
    }

    /// A refusal before the policy ran (unknown conversation, no web server).
    fn refuse(&self, request: &Request, failure: Failure, rule: &'static str) -> Failure {
        let call = monocode_core::mobile::mentioned_file::transfer::TransferCall {
            result: Err(failure.clone()),
            rule: Some(rule),
            path: string(&request.params, "path").unwrap_or_default(),
            asset: string(&request.params, "asset"),
            bytes: 0,
            outside_projects: false,
            reused: false,
        };
        self.record(&call);
        failure
    }
}

/// What a `chat.mentionedFile` call knows of the session beyond its rows.
struct Scene<'a> {
    /// When the session was created, when the database records it (Unix milliseconds).
    created: Option<u64>,
    /// The folder it runs in (its worktree when it has a live one).
    exec_cwd: &'a str,
    /// The session's own folder, the project a worktree belongs to.
    project_cwd: &'a str,
    /// The conversation is a Mono's: no freshness rule for it.
    mono: bool,
}

/// The folders a relative mention is looked for in, best first: the conversation's project, the
/// session's worktree and the project's other worktrees, the Mono's projects, then the projects
/// the device selected. A project the device did not select is never a root, so a bare name
/// cannot reach it (the rest of the rules in `mentioned_file` apply on top).
fn device_search_roots(
    project_cwd: &str,
    exec_cwd: &str,
    mono_roots: &[String],
    projects: &[monocode_core::mobile::mentioned_file::Project],
) -> Vec<String> {
    let selected: Vec<String> = projects
        .iter()
        .filter(|project| project.selected)
        .map(|project| project.root.to_string_lossy().into_owned())
        .collect();
    let project = mono_roots.first().map_or(project_cwd, String::as_str);
    monocode_core::files::links::search_roots(
        project,
        (exec_cwd != project_cwd).then_some(exec_cwd),
        mono_roots,
        &selected,
        monocode_core::files::links::project_worktrees,
    )
}

/// The context of a call: the base folder for a relative mention, the Mono's roots, the
/// projects, and the session's start and worktree for the freshness rule.
fn mention_context<'a>(
    no_texts: &'a [String],
    cwd: &'a str,
    roots: &'a [String],
    projects: &'a [monocode_core::mobile::mentioned_file::Project],
    scene: &Scene<'a>,
) -> monocode_core::mobile::mentioned_file::Context<'a> {
    use monocode_core::mobile::mentioned_file as mention;
    let mut ctx = mention::Context::new(no_texts, cwd, roots, projects);
    ctx.started = scene
        .created
        .filter(|ms| *ms >= mention::evidence::MIN_PLAUSIBLE_MS)
        .map(|ms| std::time::UNIX_EPOCH + Duration::from_millis(ms));
    ctx.mono = scene.mono;
    if scene.exec_cwd != scene.project_cwd {
        ctx.worktree = Some(mention::Worktree {
            path: scene.exec_cwd,
            project: scene.project_cwd,
        });
    }
    ctx
}

/// What the conversation says, before the older pages are added.
struct Gathered {
    source: EvidenceSource,
    /// Which state of the conversation `source` covers, for the evidence cache.
    key: (usize, usize),
    /// The session's own folder (the project it was started in).
    project_cwd: String,
    /// The folder it runs in: its worktree when it has a live one, else `project_cwd`.
    exec_cwd: String,
    /// The earliest send time of the rows read (Unix milliseconds), the fallback start of the
    /// conversation for the freshness rule.
    started: Option<u64>,
}

enum EvidenceSource {
    /// Evidence kept from an earlier call on the same state, and where the scan of the older
    /// pages stopped.
    Cached(
        Box<monocode_core::mobile::mentioned_file::Evidence>,
        Option<i64>,
    ),
    /// The assistant and tool rows to extract it from, and the store cursor of the turns above.
    Rows(Vec<Row>, Option<i64>),
}

impl Gathered {
    /// The evidence of `conversation` at `rows`: the kept one when the conversation did not move
    /// (same row count and last row length), else a copy of the rows that matter.
    fn of(
        conversation: &str,
        rows: &[Row],
        project_cwd: &str,
        exec_cwd: &str,
        cursor: Option<i64>,
    ) -> Self {
        use monocode_core::mobile::mentioned_file::evidence;
        let key = (rows.len(), rows.last().map_or(0, |row| row.text.len()));
        let source = match evidence::cached(conversation, key) {
            Some((kept, scanned_to)) => EvidenceSource::Cached(Box::new(kept), scanned_to),
            None => EvidenceSource::Rows(
                rows.iter()
                    .filter(|row| matches!(row.role.as_str(), "assistant" | "tool"))
                    .cloned()
                    .collect(),
                cursor,
            ),
        };
        Self {
            source,
            key,
            project_cwd: project_cwd.to_owned(),
            exec_cwd: exec_cwd.to_owned(),
            started: rows
                .iter()
                .filter_map(|row| row.sent_at)
                .filter(|at| {
                    *at >= monocode_core::mobile::mentioned_file::evidence::MIN_PLAUSIBLE_MS
                })
                .min(),
        }
    }
}

fn not_selected() -> Failure {
    policy::Code::NotSelected.failure()
}

/// `mono.update` fields a remote device may send. Paths, habits, workflows,
/// the browser and every access field are the desktop's alone (H-03, G4):
/// `addPath` and `removePaths` are the host's own fields, never the device's.
/// `heartbeatMinutes` and `acceptPeerMessages` only tune how often a Mono
/// wakes up by itself and whether other Monos may message it; neither widens
/// what a Mono may do (`web/docs/security.md`, G4). `autonomy` (the levels
/// removed in #316) is still accepted from an older web app and ignored.
const MONO_UPDATE_KEYS: [&str; 10] = [
    "monoId",
    "name",
    "mascot",
    "color",
    "subsessions",
    "addProject",
    "removeProject",
    "heartbeatMinutes",
    "acceptPeerMessages",
    "autonomy",
];
const SUBSESSION_KEYS: [&str; 4] = ["harness", "model", "effort", "account"];
/// The most characters of an account id a device may name.
const ACCOUNT_ID_MAX: usize = 128;

/// Refuses a `mono.create` or `mono.update` that names anything beyond a
/// Mono's look, model, project list, heartbeat and peer-message switch, so a
/// remote device cannot enable or raise full-access abilities of a Mono
/// through them (security finding H1). Values are checked as well, so a
/// malformed one never reaches the roster.
fn check_mono_fields(method: &str, params: &Value) -> Result<(), Failure> {
    let forbidden = || policy::Code::Forbidden.failure();
    let invalid = || Failure::from("Invalid mobile parameters");
    let allowed: &[&str] = if method == "mono.create" {
        &[]
    } else {
        &MONO_UPDATE_KEYS
    };
    if let Some(map) = params.as_object() {
        if map.keys().any(|key| !allowed.contains(&key.as_str())) {
            return Err(forbidden());
        }
        if let Some(sub) = map.get("subsessions").and_then(Value::as_object) {
            if sub
                .keys()
                .any(|key| !SUBSESSION_KEYS.contains(&key.as_str()))
            {
                return Err(forbidden());
            }
            // An id only: never a label, token or address.
            if let Some(account) = sub.get("account")
                && !account.is_null()
                && !account.as_str().is_some_and(|id| {
                    !id.is_empty()
                        && id.chars().count() <= ACCOUNT_ID_MAX
                        && id.chars().all(|c| !c.is_control() && !c.is_whitespace())
                })
            {
                return Err(invalid());
            }
        }
        if let Some(minutes) = map.get("heartbeatMinutes")
            && monocode_core::mono::heartbeat::remote_minutes(minutes).is_none()
        {
            return Err(invalid());
        }
        if map
            .get("acceptPeerMessages")
            .is_some_and(|on| !on.is_boolean())
        {
            return Err(invalid());
        }
    }
    Ok(())
}

/// The access mode a remote device asked for, if any. Full access is never
/// enabled remotely on a session (H-03); a Mono's own chat is [`mono_remote_access`].
fn remote_access(params: &Value) -> Result<Option<AccessMode>, Failure> {
    let Some(mode) = params["runtimeMode"].as_str() else {
        return Ok(None);
    };
    if !crate::conversation::mobile_access_modes().any(|(id, ..)| id == mode) {
        return Ok(None);
    }
    match AccessMode::from_id(mode) {
        AccessMode::FullAccess => Err(policy::Code::Forbidden.failure()),
        access => Ok(Some(access)),
    }
}

/// The access mode a remote device asked for on a Mono's own chat. Full access is allowed only
/// for a web device with Control whose call the host marked as carrying a verified passkey ticket
/// (`ticketVerified`, never a device's own copy) and that confirmed the warning. The policy layer
/// checked the same before the call got here; this is the app's own check of the host's flag.
fn mono_remote_access(
    device: &DeviceContext,
    params: &Value,
) -> Result<Option<AccessMode>, Failure> {
    if params["runtimeMode"].as_str() != Some(AccessMode::FullAccess.id()) {
        return remote_access(params);
    }
    if device.kind != DeviceKind::Web || device.permission != policy::Permission::Control {
        return Err(policy::Code::Forbidden.failure());
    }
    if params["confirmFullAccess"] != true {
        return Err(policy::Code::Forbidden.failure());
    }
    if params[policy::TICKET_VERIFIED] != true {
        return Err(policy::Code::FreshRequired.failure());
    }
    Ok(Some(AccessMode::FullAccess))
}

/// The permission modes any remote device may pick: never full access.
fn remote_runtime_modes() -> Vec<Value> {
    crate::conversation::mobile_access_modes()
        .filter(|(id, ..)| *id != AccessMode::FullAccess.id())
        .map(|(id, label, hint)| json!({"id": id, "label": label, "hint": hint}))
        .collect()
}

/// Desktop default access, never full access for a session a remote device starts.
fn remote_default_access(access: AccessMode) -> AccessMode {
    match access {
        AccessMode::FullAccess => AccessMode::Supervised,
        other => other,
    }
}

impl Shell {
    pub(super) fn init_mobile_host(&mut self, cx: &mut Context<Self>) {
        // GPUI's deterministic executor cannot be woken by the link's threads.
        if cx.is_test() {
            return;
        }
        let Some(path) = locked(&self.store)
            .ok()
            .and_then(|store| store.data_dir().map(|dir| dir.join("mobile-access.json")))
        else {
            return;
        };
        if let Some(dir) = path.parent() {
            policy::install_settings(policy::load_settings(&dir.join(policy::SETTINGS_FILE)));
            audit::init(dir);
            monocode_core::mobile::relay_log::init(dir);
        }
        let (host, events) = match MobileHost::open(path) {
            Ok(opened) => opened,
            Err(error) => {
                self.error = Some(format!("Mobile access: {error}"));
                return;
            }
        };
        // The web terminal runs its shells on the same pseudo-terminals as the dock.
        host.set_shell_spawner(std::sync::Arc::new(crate::terminal::WebShellSpawner));
        web_link::start(&host);
        self.watch_peer_presence(&host, cx);
        self.mobile.host = Some(host);
        // Close the link and release the router mapping with the app.
        cx.on_app_quit(|this, _| {
            this.shutdown_mobile_host();
            async {}
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this
                    .update_in(cx, |this, window, cx| {
                        this.handle_mobile_event(event, window, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                if this
                    .update(cx, |this, cx| {
                        this.publish_mobile_catalog(cx);
                        this.peer_housekeeping(cx);
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(PUBLISH_INTERVAL).await;
            }
        })
        .detach();
    }

    pub(super) fn shutdown_mobile_host(&mut self) {
        if let Some(host) = &self.mobile.host {
            host.shutdown();
        }
    }

    /// The key fingerprint of a paired device, for the audit lines the app
    /// writes itself. Empty for a device the host no longer lists.
    pub(crate) fn mobile_fingerprint(&self, device_id: &str) -> String {
        self.mobile
            .host
            .as_ref()
            .and_then(|host| {
                host.status()
                    .devices
                    .into_iter()
                    .find(|device| device.id == device_id)
            })
            .map(|device| device.fingerprint)
            .unwrap_or_default()
    }

    fn handle_mobile_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Request(request) => self.handle_mobile_request(request, window, cx),
            Event::Watch(start) => self.start_mobile_watch(start, cx),
            Event::Peer(call) => self.handle_peer_call(call, cx),
            Event::WatchStop(id) => {
                self.mobile.watches.remove(&id);
            }
        }
    }

    // MARK: catalog

    /// The id of a rail project's path on the wire.
    pub(crate) fn mobile_project_id(path: &str) -> String {
        project_id(path)
    }

    /// Projects on the rail and those Monos work in.
    pub(super) fn mobile_projects(&self, cx: &App) -> Vec<String> {
        let mut paths: Vec<String> = Vec::new();
        let monos = self
            .monos
            .as_ref()
            .map(|m| {
                m.read(cx)
                    .roster
                    .monos
                    .iter()
                    .flat_map(|mono| mono.projects.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for path in self.workspace.projects.iter().cloned().chain(monos) {
            if !path.is_empty()
                && path != "~"
                && !paths.iter().any(|p| {
                    monocode_core::files::path_key(p) == monocode_core::files::path_key(&path)
                })
            {
                paths.push(path);
            }
        }
        paths
    }

    fn mobile_project_path(
        &self,
        id: &str,
        device: &DeviceContext,
        cx: &App,
    ) -> Result<String, Failure> {
        if !in_selection(&device.projects, id) {
            return Err(not_selected());
        }
        cloud::reject_non_local_project(device, id)?;
        self.mobile_projects(cx)
            .into_iter()
            .find(|path| project_id(path) == id)
            .ok_or_else(|| "Project is no longer available".into())
    }

    /// What a new session in `cwd` starts with, as a new desktop tab would.
    fn mobile_defaults(&self, cwd: &str, cx: &App) -> (Kind, Option<String>, AccessMode) {
        let choice = self.new_chat_choice(cwd);
        let model = choice
            .model
            .and_then(|model| monocode_core::store::native_model(&model, choice.kind.id()));
        (
            choice.kind,
            model,
            remote_default_access(crate::conversation::default_access(cx)),
        )
    }

    fn mobile_catalog_sessions(&self, paths: &[String], cx: &App) -> Vec<CatalogEntry> {
        self.catalog_sessions(paths, false, cx)
    }

    /// The catalog's sessions. A phone sees what the sidebar shows. The Chief also sees the
    /// sessions a Mono started that the sidebar hides, because who owns a session is what it
    /// asks; the chats, habit runs, workflow questions and workers stay hidden from both.
    fn catalog_sessions(&self, paths: &[String], for_chief: bool, cx: &App) -> Vec<CatalogEntry> {
        let mut ids = self.order.clone();
        if for_chief {
            let listed: HashSet<i64> = ids.iter().copied().collect();
            ids.extend(
                self.session_summaries
                    .keys()
                    .copied()
                    .filter(|id| !listed.contains(id)),
            );
        }
        let paths_key = paths_key(paths);
        {
            let mut memos = self.catalog_memos.borrow_mut();
            if memos.len() > self.session_summaries.len() + 16 {
                memos.retain(|id, _| self.session_summaries.contains_key(id));
            }
        }
        ids.iter()
            .filter(|id| {
                !self.sidebar_hidden_sessions.contains(id)
                    || (for_chief
                        && self
                            .monos
                            .as_ref()
                            .is_some_and(|m| m.read(cx).owned_by_a_mono(**id)))
            })
            .filter_map(|&id| {
                let metadata = self.session_metadata(id, cx);
                let summary = metadata.summary;
                if summary.archived
                    || !summary.has_messages
                    || self.orchestration_worker(id)
                    // A step's session is read in its run; the phone and web list never has it.
                    // The Chief still sees it, as it sees what a Mono started.
                    || (!for_chief && self.is_workflow_step(id))
                    || self.monos.as_ref().is_some_and(|m| {
                        let m = m.read(cx);
                        if for_chief {
                            m.is_mono_session(id)
                        } else {
                            m.hidden_session(id)
                        }
                    })
                {
                    return None;
                }
                self.catalog_entry(id, paths, paths_key, cx)
            })
            .collect()
    }

    /// One session as the catalog lists it. None when no project holds it. The caller has
    /// decided that it is listed.
    fn catalog_entry(
        &self,
        id: i64,
        paths: &[String],
        paths_key: u64,
        cx: &App,
    ) -> Option<CatalogEntry> {
        let summary = self.session_metadata(id, cx).summary;
        // A session nobody has open, and that is neither cloud nor remote, answers
        // from its last entry until its summary or the project list changes: a catalog
        // tick then does the work only for what changed.
        let memo_key = (!self.sessions.contains_key(&id)
            && !self.cloud_marks.contains_key(&id)
            && !summary
                .cwd
                .starts_with(monocode_core::remote::REMOTE_PATH_PREFIX))
        .then(|| catalog_memo_key(summary, paths_key));
        if let Some(memo) = memo_key.and_then(|key| {
            self.catalog_memos
                .borrow()
                .get(&id)
                .filter(|memo| memo.key == key)
                .cloned()
        }) {
            return Some(CatalogEntry {
                id,
                project: memo.project,
                summary: memo.summary,
                live: None,
                cloud: memo.cloud,
            });
        }
        self.catalog_rebuilds.set(self.catalog_rebuilds.get() + 1);
        let key = monocode_core::files::path_key(&summary.cwd);
        let rail = paths
            .iter()
            .find(|path| monocode_core::files::path_key(path) == key)
            .map(|path| project_id(path));
        // Only web devices are told of a session a phone never saw.
        let web_only = rail.is_none();
        let project = rail.or_else(|| cloud::catalog_project_of(self, id, summary, paths))?;
        let cloud = cloud::card_view(self, id, web_only);
        let live = self.sessions.get(&id).map(|view| {
            let view = view.read(cx);
            mobile_catalog::LiveSession {
                loaded: view.history_loaded(),
                metadata: monocode_core::store::MobileSessionMetadata {
                    model: view.mobile_model().map(str::to_owned),
                    branch: view.branch_name().map(str::to_owned),
                    worktree_cwd: view.settings.worktree_cwd.clone(),
                    worktree_removed: view.settings.worktree_removed,
                    access: view.settings.access,
                },
                busy: view.busy,
                waiting: match view.mobile_waiting(cx) {
                    Some(crate::conversation::MobileWaiting::Approval) => Some("approval"),
                    Some(crate::conversation::MobileWaiting::Question) => Some("question"),
                    None => None,
                },
                context: Some(view.mobile_context(cx)),
            }
        });
        if let (Some(key), None) = (memo_key, &live) {
            self.catalog_memos.borrow_mut().insert(
                id,
                CatalogMemo {
                    key,
                    project: project.clone(),
                    summary: summary.clone(),
                    cloud: cloud.clone(),
                },
            );
        }
        Some(CatalogEntry {
            id,
            project,
            summary: summary.clone(),
            live,
            cloud,
        })
    }

    /// The sessions a Mono started that `listed` leaves out because the sidebar hides them, newest
    /// first. Mono chats, habit runs, workflow steps and questions, workers and the Chief stay
    /// out. With `idle_limit`, those that neither run nor wait for the user are cut to that many
    /// for each Mono and folder, before anything is built for the rest: the catalog tick must not
    /// pay for every finished launch.
    fn mono_started_sessions(
        &self,
        paths: &[String],
        listed: &HashSet<i64>,
        idle_limit: Option<usize>,
        cx: &App,
    ) -> Vec<MonoStarted> {
        let Some(monos) = self.monos.as_ref().map(|m| m.read(cx)) else {
            return Vec::new();
        };
        let mut found: Vec<(u64, i64, Vec<&str>)> = monos
            .started_sessions()
            .into_iter()
            .filter(|(id, _)| !listed.contains(id) && self.session_summaries.contains_key(id))
            .map(|(id, owners)| (self.session_metadata(id, cx).summary.updated_at, id, owners))
            .collect();
        found.sort_unstable_by(|a, b| b.cmp(a));
        let paths_key = paths_key(paths);
        let mut idle: HashMap<(&str, &str), usize> = HashMap::new();
        // Folders no project holds: looked up once, not for every session in them.
        let mut unlisted: HashSet<&str> = HashSet::new();
        let mut started = Vec::new();
        for (_, id, owners) in found {
            let metadata = self.session_metadata(id, cx);
            let summary = metadata.summary;
            let at_work = metadata.busy
                || metadata.remote_waiting
                || self
                    .sessions
                    .get(&id)
                    .is_some_and(|view| view.read(cx).mobile_waiting(cx).is_some());
            // A cloud session belongs to a project whatever its folder is.
            let placed = self.cloud_marks.contains_key(&id);
            let count = idle.entry((owners[0], summary.cwd.as_str())).or_default();
            if (!at_work && idle_limit.is_some_and(|limit| *count >= limit))
                || (!placed && unlisted.contains(summary.cwd.as_str()))
                || summary.archived
                || !summary.has_messages
                || monos.is_mono_session(id)
                || self.orchestration_worker(id)
                || self.is_workflow_step(id)
            {
                continue;
            }
            let Some(entry) = self.catalog_entry(id, paths, paths_key, cx) else {
                if !placed {
                    unlisted.insert(&summary.cwd);
                }
                continue;
            };
            if !at_work {
                *count += 1;
            }
            started.push(MonoStarted {
                entry,
                monos: owners.into_iter().map(str::to_owned).collect(),
                at_work,
            });
        }
        started
    }

    /// `sessions.list` with `includeMonoSessions`: the cards of every hidden session a Mono
    /// started in the project. The host scopes them to the device, merges them with its own list
    /// and cuts the page. Built only when a device asks, never by the catalog tick.
    fn mobile_mono_sessions(&mut self, request: Request, cx: &mut Context<Self>) {
        let project = string(&request.params, "projectId").unwrap_or_default();
        let paths = self.mobile_projects(cx);
        let listed = self
            .mobile_catalog_sessions(&paths, cx)
            .iter()
            .map(|entry| entry.id)
            .collect();
        let mut started = self.mono_started_sessions(&paths, &listed, None, cx);
        started.retain(|started| started.entry.project == project);
        let store = self.store.clone();
        let mut ids = self.mobile.ids.clone();
        let work = cx.background_executor().spawn(async move {
            let saved = {
                let store = locked(&store)?;
                persisted_ids(&store, &mut ids, started.iter().map(|s| s.entry.id));
                store.mobile_session_metadata()?
            };
            let mut branches = HashMap::new();
            let cards: Vec<Value> = started
                .iter()
                .filter_map(|started| started.card(&ids, &saved, &mut branches))
                .collect();
            let ids: Vec<(i64, String)> = started
                .iter()
                .filter_map(|s| Some((s.entry.id, ids.get(&s.entry.id)?.clone())))
                .collect();
            Ok::<_, String>((cards, ids))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            if let Ok((_, ids)) = &result {
                let _ = this.update(cx, |this, _| this.mobile.ids.extend(ids.iter().cloned()));
            }
            request.reply(
                result
                    .map(|(cards, _)| json!({"monoSessions": cards}))
                    .map_err(Failure::from),
            );
        })
        .detach();
    }

    /// The sessions the Chief's overview reads: the phone catalog's own list
    /// (`catalog_sessions`), so both agree on what is hidden: archived and empty sessions,
    /// Mono chats, the Chief's chat, habit runs, workflow questions and workers.
    pub(crate) fn chief_catalog(&self, cx: &App) -> crate::monos::chief::Catalog {
        let paths = self.mobile_projects(cx);
        let entries = self.catalog_sessions(&paths, true, cx);
        let projects: Vec<(String, String)> = paths
            .iter()
            .map(|path| (path.clone(), self.appearance(path).label(path).to_string()))
            .collect();
        let sessions = entries
            .into_iter()
            .map(|entry| {
                let path = paths
                    .iter()
                    .find(|path| project_id(path) == entry.project)
                    .cloned()
                    .unwrap_or_else(|| monocode_core::files::path_key(&entry.summary.cwd));
                let name = projects
                    .iter()
                    .find(|(known, _)| *known == path)
                    .map(|(_, name)| name.clone())
                    .unwrap_or_else(|| path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned());
                let cloud = entry.cloud.as_ref().map(|view| {
                    let mut card = json!({});
                    cloud::annotate_card(&mut card, Some(view));
                    card
                });
                crate::monos::chief::SessionFact {
                    id: entry.id,
                    title: entry.summary.title.clone(),
                    provider: entry.summary.provider.clone(),
                    cwd: entry.summary.cwd.clone(),
                    updated_at: entry.summary.updated_at,
                    project: path,
                    project_name: name,
                    live: entry.live,
                    cloud,
                }
            })
            .collect();
        crate::monos::chief::Catalog {
            focused: self.workspace.active,
            projects,
            sessions,
        }
    }

    /// Whether a publish may start now. While one runs, the ask is kept so it runs again after.
    fn claim_publish(&mut self) -> bool {
        if self.mobile.publishing {
            self.mobile.republish = true;
            return false;
        }
        self.mobile.publishing = true;
        true
    }

    pub(super) fn publish_mobile_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.mobile.host.clone() else {
            return;
        };
        if !host.enabled() || !self.claim_publish() {
            return;
        }
        self.refresh_chief_web(cx);
        let work = self.mobile_catalog_work(cx);
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.mobile.publishing = false;
                if let Ok((catalog, ids, previews)) = result {
                    this.mobile.ids = ids;
                    this.mobile.mono_previews = previews;
                    let _ = host.publish(catalog);
                }
                if std::mem::take(&mut this.mobile.republish) {
                    this.publish_mobile_catalog(cx);
                }
            });
        })
        .detach();
    }

    /// The catalog `workspace.list` answers, built now, for tests of other modules.
    #[cfg(test)]
    pub(crate) fn mobile_catalog_for_test(&mut self, cx: &mut Context<Self>) -> Task<Value> {
        let work = self.mobile_catalog_work(cx);
        cx.background_executor()
            .spawn(async move { work.await.expect("the catalog was built").0 })
    }

    /// Builds the catalog every device is told of (`workspace.list`, `sessions.list`): the
    /// reads of the shell's state happen now, the saved-history reads on a worker. Web-only
    /// sessions and projects are marked; the host scopes the catalog per device.
    #[allow(clippy::type_complexity)]
    fn mobile_catalog_work(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Task<Result<(Value, HashMap<i64, String>, HashMap<i64, MonoPreview>), String>> {
        let paths = self.mobile_projects(cx);
        let entries = self.mobile_catalog_sessions(&paths, cx);
        let listed = entries.iter().map(|entry| entry.id).collect();
        let started = self.mono_started_sessions(&paths, &listed, Some(IDLE_MONO_SESSIONS), cx);
        let extra = cloud::web_only_projects(
            entries
                .iter()
                .chain(started.iter().map(|started| &started.entry))
                .filter_map(|entry| Some((entry.cloud.as_ref()?, entry.summary.cwd.as_str()))),
        );
        let projects: Vec<Value> = paths
            .iter()
            .chain(&extra)
            .map(|path| {
                let appearance = self.appearance(path);
                let (kind, model, access) = self.mobile_defaults(path, cx);
                let mut project = json!({
                    "id": project_id(path),
                    "path": path,
                    "name": appearance.label(path),
                    "machine": "Desktop",
                    "branch": "",
                    "color": hex(appearance.color(path)),
                    "additions": 0,
                    "deletions": 0,
                    "defaultHarness": kind.id(),
                    "defaultModelName": pickers::cached_model_name(kind, model.as_deref()).to_string(),
                    "defaultRuntimeMode": access.id(),
                });
                if let Some(model) = model {
                    project["defaultModel"] = json!(mobile_catalog::model_id(kind, Some(&model)));
                }
                if let Some(mascot) = appearance.mascot {
                    project["mascot"] = json!(mascot);
                }
                if extra.contains(path) {
                    cloud::mark_web_only(&mut project, path);
                }
                project
            })
            .collect();
        // Each rail project's folders, in the sidebar's order; web devices get them.
        let project_folders: Vec<(String, monocode_core::session_groups::Folder)> = paths
            .iter()
            .flat_map(|path| {
                let id = project_id(path);
                self.groups_of_project(path)
                    .folders
                    .into_iter()
                    .map(move |folder| (id.clone(), folder))
            })
            .collect();
        let monos: Vec<(monocode_core::mono::Mono, Option<Value>)> = self
            .monos
            .as_ref()
            .map(|m| {
                let manager = m.read(cx);
                manager
                    .roster
                    .monos
                    .iter()
                    .map(|mono| {
                        let live = manager.open_chat(&mono.id).map(|chat| {
                            let chat = chat.read(cx);
                            let rows = chat.transcript.read(cx).source_rows();
                            let last = turns::messages(rows).pop();
                            json!({
                                "status": chat.mono_status(),
                                "needsYou": chat.mono_needs_you(),
                                "busy": chat.busy,
                                "harness": chat.summary.provider,
                                "model": mobile_catalog::model_id(Kind::from_id(&chat.summary.provider), chat.mobile_model()),
                                "lastMessage": turns::mono_preview(last.map(|m| m["text"].clone()).unwrap_or(json!(""))),
                                "lastActiveAt": chat.summary.updated_at,
                                // "checkpoint" or "compacting" while Compact now runs, else null.
                                "compactPhase": manager.compact_phase(&mono.id),
                            })
                        });
                        (mono.clone(), live)
                    })
                    .collect()
            })
            .unwrap_or_default();
        // A Mono's conversation not open here still shows its last message
        // on the phone, read from its saved history.
        let saved_monos: Vec<(i64, Option<u64>)> = monos
            .iter()
            .filter(|(_, live)| live.is_none())
            .filter_map(|(mono, _)| mono.session_id)
            .map(|id| (id, self.session_summaries.get(&id).map(|s| s.updated_at)))
            .collect();
        let chief = self.monos.as_ref().map_or_else(
            || json!({"enabled": false, "openCount": 0}),
            |m| m.read(cx).chief_catalog_entry(cx),
        );
        let mut previews = self.mobile.mono_previews.clone();
        let store = self.store.clone();
        let mut ids = self.mobile.ids.clone();
        cx.background_executor().spawn(async move {
            let saved = {
                let store = locked(&store)?;
                let started = started.iter().map(|started| started.entry.id);
                let chats = monos.iter().filter_map(|(mono, _)| mono.session_id);
                persisted_ids(&store, &mut ids, entries.iter().map(|entry| entry.id).chain(started).chain(chats));
                for (id, updated_at) in &saved_monos {
                    let fresh = previews
                        .get(id)
                        .is_some_and(|p| updated_at.is_some_and(|at| at == p.updated_at));
                    if fresh {
                        continue;
                    }
                    let Ok(history) = store.load(*id) else {
                        continue;
                    };
                    let text = turns::mono_preview(
                        turns::messages(&history.rows)
                            .pop()
                            .map(|m| m["text"].clone())
                            .unwrap_or(json!("")),
                    );
                    previews.insert(*id, MonoPreview { updated_at: updated_at.unwrap_or(0), text });
                }
                previews.retain(|id, _| saved_monos.iter().any(|(saved, _)| saved == id));
                store.mobile_session_metadata()?
            };
            let mut branches = HashMap::new();
            let projects: Vec<_> = projects.into_iter().map(|mut project| {
                // A remote project has no path to read a branch from.
                if let Some(cwd) = project["path"].as_str().map(str::to_owned) {
                    project["branch"] = json!(mobile_catalog::checkout_branch(&cwd, &mut branches));
                }
                project
            }).collect();
            let mut sessions: Vec<Value> = entries
                .iter()
                .filter_map(|entry| entry.card(&ids, &saved, &mut branches))
                .collect();
            sessions.sort_by_key(|s| std::cmp::Reverse(s["updatedAt"].as_u64()));
            // Newest first already.
            let mono_sessions: Vec<Value> = started
                .iter()
                .filter_map(|started| started.card(&ids, &saved, &mut branches))
                .collect();
            // The host cuts each folder to the sessions a device sees.
            let folders: Vec<Value> = project_folders
                .iter()
                .map(|(project, folder)| folders::folder_card(project, folder, |id| ids.get(&id).cloned()))
                .collect();
            let monos: Vec<Value> = monos
                .into_iter()
                .map(|(mono, live)| {
                    let mut value = json!({
                        "id": mono.id,
                        "name": mono.label(),
                        "mascot": mono.mascot,
                        "color": hex(mono.color),
                        "projectIds": mono.projects.iter().map(|p| project_id(p)).collect::<Vec<_>>(),
                        "unread": 0,
                        "status": "idle",
                        "busy": false,
                        "live": live.is_some(),
                        "lastMessage": "",
                        "lastActiveAt": 0,
                    });
                    if let Some(session) = mono.session_id.and_then(|id| ids.get(&id)) {
                        value["sessionId"] = json!(session);
                    }
                    if let Some(subsessions) = &mono.subsessions {
                        value["subsessions"] = json!(subsessions);
                    }
                    if let Some(preview) = mono.session_id.and_then(|id| previews.get(&id)) {
                        value["lastMessage"] = preview.text.clone();
                        value["lastActiveAt"] = json!(preview.updated_at);
                    }
                    if let Some(live) = live {
                        for (key, field) in live.as_object().into_iter().flatten() {
                            if !field.is_null() {
                                value[key] = field.clone();
                            }
                        }
                    }
                    value
                })
                .collect();
            Ok::<_, String>((
                // `monoTools`: this desktop answers the phone's Mono profile,
                // editing, reset, delete and create; the older app doesn't,
                // and its phones hide them. `push`: it notifies phones through
                // Expo, so they no longer post their own alerts. `monoFiles`:
                // it reads and saves a Mono's soul and memory for the phone.
                json!({"projects": projects, "monos": monos, "sessions": sessions, "monoSessions": mono_sessions, "folders": folders, "chief": chief, "monoTools": true, "push": true, "monoFiles": true}),
                ids,
                previews,
            ))
        })
    }

    // MARK: requests

    /// The session a remote device names, for the approvals module: selection
    /// applies as for any request, and a Mono's own chat is not a session.
    pub(crate) fn mobile_approval_session(
        &self,
        id: &str,
        device: &DeviceContext,
        cx: &App,
    ) -> Result<i64, Failure> {
        match self.mobile_target(id, device, cx)? {
            Target::Session(id) => Ok(id),
            Target::Mono(_) | Target::Chief => Err(policy::Code::UnsupportedTarget.failure()),
        }
    }

    /// Records that `request_id` of `session` is being answered by a remote
    /// device. False when it was answered before, so the second answer is
    /// refused. Checked and recorded in one step; the oldest of the last
    /// [`MAX_ANSWERED`] pairs is forgotten first.
    pub(crate) fn mobile_claim_answer(&mut self, session: i64, request_id: &str) -> bool {
        let key = (session, request_id.to_owned());
        if !self.mobile.answered_set.insert(key.clone()) {
            return false;
        }
        self.mobile.answered.push_back(key);
        while self.mobile.answered.len() > MAX_ANSWERED {
            if let Some(oldest) = self.mobile.answered.pop_front() {
                self.mobile.answered_set.remove(&oldest);
            }
        }
        true
    }

    /// Whether a remote device already answered `request_id` of `session`.
    pub(crate) fn mobile_was_answered(&self, session: i64, request_id: &str) -> bool {
        self.mobile
            .answered_set
            .contains(&(session, request_id.to_owned()))
    }

    /// The catalog project id of a session, for audit lines.
    pub(crate) fn mobile_session_project(&self, session: i64, cx: &App) -> Option<String> {
        let summary = self.session_summaries.get(&session)?;
        let key = monocode_core::files::path_key(&summary.cwd);
        let projects = self.mobile_projects(cx);
        projects
            .iter()
            .find(|path| monocode_core::files::path_key(path) == key)
            .map(|path| project_id(path))
            .or_else(|| cloud::catalog_project_of(self, session, summary, &projects))
    }

    /// The open conversation of a session, for the approvals module.
    pub(crate) fn mobile_session_view(&self, id: i64) -> Option<Entity<Conversation>> {
        self.sessions.get(&id).cloned()
    }

    /// The session a cloud request names, checked against the device's
    /// selection like every other request (H-10).
    pub(super) fn mobile_cloud_session(
        &self,
        id: &str,
        device: &DeviceContext,
        cx: &App,
    ) -> Result<i64, Failure> {
        match self.mobile_target(id, device, cx)? {
            Target::Session(session) => Ok(session),
            Target::Mono(_) | Target::Chief => Err(policy::Code::UnsupportedTarget.failure()),
        }
    }

    fn mobile_target(&self, id: &str, device: &DeviceContext, cx: &App) -> Result<Target, Failure> {
        if id == policy::CHIEF_CONVERSATION {
            // The Chief reads every session of every project: only a device with no narrowing.
            if !policy::chief_visible(device) {
                return Err(not_selected());
            }
            return self
                .monos
                .as_ref()
                .is_some_and(|m| m.read(cx).chief_enabled())
                .then_some(Target::Chief)
                .ok_or_else(|| "The Chief is turned off".into());
        }
        if let Some(mono) = id.strip_prefix("mono:") {
            if !in_selection(&device.monos, mono) {
                return Err(not_selected());
            }
            return self
                .monos
                .as_ref()
                .is_some_and(|m| m.read(cx).roster.get(mono).is_some())
                .then(|| Target::Mono(mono.to_owned()))
                .ok_or_else(|| "Mono is no longer available".into());
        }
        let session = self
            .mobile
            .ids
            .iter()
            .find(|(_, persisted)| *persisted == id)
            .map(|(id, _)| *id)
            .or_else(|| locked(&self.store).ok()?.resolve_existing_session_id(id))
            .filter(|id| self.session_summaries.contains_key(id))
            .ok_or("Session is no longer available")?;
        let paths = self.mobile_projects(cx);
        cloud::refuse_web_only_for_phone(self, device, session, &paths)?;
        // A Mono's own chat, habit and workflow sessions belong to that Mono
        // and are served only to a device that selected it (H-02).
        if device.monos.is_some()
            && let Some(monos) = self.monos.as_ref()
        {
            let monos = monos.read(cx);
            let owner = monos
                .roster
                .of_session(session)
                .or_else(|| {
                    monos
                        .roster
                        .monos
                        .iter()
                        .find(|m| m.habit_sessions.contains(&session))
                })
                .map(|mono| Some(mono.id.as_str()));
            // A session hidden for a workflow's question to a Mono has no single owner here. The
            // sessions a workflow run starts are ordinary project sessions and are not in the
            // roster, so this rule does not touch them.
            let owner = owner.or_else(|| {
                monos
                    .roster
                    .hidden_sessions
                    .contains(&session)
                    .then_some(None)
            });
            if let Some(owner) = owner
                && !owner.is_some_and(|mono| in_selection(&device.monos, mono))
            {
                return Err(not_selected());
            }
        }
        if device.projects.is_some() {
            // A session that maps to no project is refused for a narrowed device.
            let project = self.session_summaries.get(&session).and_then(|summary| {
                let key = monocode_core::files::path_key(&summary.cwd);
                paths
                    .iter()
                    .find(|path| monocode_core::files::path_key(path) == key)
                    .map(|path| project_id(path))
                    .or_else(|| cloud::target_project_of(self, device, session, summary, &paths))
            });
            if !project.is_some_and(|project| in_selection(&device.projects, &project)) {
                return Err(not_selected());
            }
        }
        Ok(Target::Session(session))
    }

    /// The sessions a Mono started, as the cards in its chat show them on the
    /// phone: the phone's IDs for each and the project it runs in, its title
    /// and how it stands. None for a session's own conversation.
    fn mobile_launches(
        &self,
        target: &Target,
        device: &DeviceContext,
        cx: &App,
    ) -> HashMap<i64, Value> {
        let Target::Mono(mono) = target else {
            return HashMap::new();
        };
        let Some(mono) = self
            .monos
            .as_ref()
            .and_then(|m| m.read(cx).roster.get(mono).cloned())
        else {
            return HashMap::new();
        };
        let projects = self.mobile_projects(cx);
        crate::monos::cards::launch_views(&mono, self, cx)
            .into_iter()
            .filter_map(|(id, view)| {
                // A worktree's session belongs to the project it was made from.
                let cwd = view.cwd.as_str();
                let project = projects
                    .iter()
                    .find(|path| {
                        monocode_core::files::path_key(path) == monocode_core::files::path_key(cwd)
                    })
                    .or_else(|| {
                        mono.projects.iter().find(|path| {
                            projects.contains(path) && cwd.starts_with(path.as_str())
                        })
                    });
                let web_only = cloud::web_only_session(self, id, &projects);
                let card_project = match project {
                    Some(path) => project_id(path),
                    None => self
                        .session_summaries
                        .get(&id)
                        .and_then(|summary| cloud::catalog_project_of(self, id, summary, &projects))
                        .unwrap_or_else(|| cloud::opaque_or_local_id(cwd)),
                };
                if !launch_shown(device, web_only, &card_project) {
                    return None;
                }
                let name = match project {
                    Some(path) => self.appearance(path).label(path),
                    None => std::path::Path::new(cwd)
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                };
                let phone_id = self.mobile.ids.get(&id).cloned().unwrap_or_else(|| {
                    locked(&self.store)
                        .ok()
                        .and_then(|store| store.persisted_session_id(id).ok())
                        .unwrap_or_else(|| id.to_string())
                });
                let card = json!({
                    "id": phone_id,
                    "projectId": card_project,
                    "project": name,
                    "title": monocode_core::session_title::display_title(&view.title, &view.harness),
                    "harness": view.harness,
                    // One the desktop can't find any more reads as done.
                    "state": if view.state == "unavailable" { "done" } else { view.state },
                });
                Some((id, card))
            })
            .collect()
    }

    /// The commands the Chief relayed to the Mono of `target`, by stored proposal id, as the
    /// Mono's turns draw them ("From you, via <name>"). Empty for any other conversation.
    fn mobile_chief_relays(&self, target: &Target, cx: &App) -> HashMap<String, Value> {
        let (Target::Mono(mono), Some(monos)) = (target, self.monos.as_ref()) else {
            return HashMap::new();
        };
        let monos = monos.read(cx);
        if !monos.chief_enabled() {
            return HashMap::new();
        }
        let name = monos.chief_label();
        relay_proposals(monos.chief_proposals(), mono)
            .map(|p| {
                (
                    p.id.clone(),
                    json!({"proposalId": p.id, "instruction": p.instruction, "chiefName": name}),
                )
            })
            .collect()
    }

    /// Rebuilds the Chief's web value once the update that asked is over (its notes read the
    /// shell), then pushes it to the watches when it changed.
    pub(super) fn refresh_chief_web(&mut self, cx: &mut Context<Self>) {
        let Some(monos) = self.monos.clone() else {
            return;
        };
        let shell = cx.weak_entity();
        cx.defer(move |cx| {
            let value = monos.read(cx).chief_web_value(cx);
            let _ = shell.update(cx, |this, cx| {
                let value = value["enabled"].as_bool().unwrap_or(false).then_some(value);
                if this.mobile.chief_web != value {
                    this.mobile.chief_web = value;
                    this.schedule_mobile_push(cx);
                }
            });
        });
    }

    pub(super) fn mobile_session_id(&mut self, id: i64) -> String {
        if let Some(value) = self.mobile.ids.get(&id) {
            return value.clone();
        }
        let value = locked(&self.store)
            .ok()
            .and_then(|store| store.persisted_session_id(id).ok())
            .unwrap_or_else(|| id.to_string());
        self.mobile.ids.insert(id, value.clone());
        value
    }

    pub(crate) fn handle_mobile_request(
        &mut self,
        request: Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let method = request.method.clone();
        match method.as_str() {
            "conversation.read" | "conversation.older" => self.mobile_read(request, cx),
            "conversation.attachment" => self.mobile_attachment(request, cx),
            "sessions.list" => self.mobile_mono_sessions(request, cx),
            "models.list" => self.mobile_models(request, cx),
            "commands.list" => self.mobile_commands_list(request, cx),
            "accounts.usage" => self.mobile_usage(request, cx),
            "host.health" => self.mobile_host_health(request, cx),
            "desktop.updateStatus" | "desktop.update" => self.mobile_update(request, cx),
            "cloudSettings.get"
            | "cloudSettings.update"
            | "cloudSettings.removePlan"
            | "cloudSettings.removeAccount" => self.mobile_cloud_settings(request, cx),
            "visual.dispatch" => self.mobile_visual_dispatch(request, cx),
            "workflows.list" | "workflows.runs" => self.mobile_workflows(request, cx),
            "mono.document" => self.mobile_document(request, cx),
            "mono.profile" | "mono.update" | "mono.delete" | "mono.create" => {
                self.mobile_mono(request, cx)
            }
            "mono.file" | "mono.saveFile" => self.mobile_mono_file(request, cx),
            "mono.board" | "mono.boardUpdate" => self.mobile_mono_board(request, cx),
            "mono.actionLog" => self.mobile_mono_action_log(request, cx),
            "mono.runAction" => self.mobile_mono_run_action(request, cx),
            "chief.profile" | "chief.proposals" | "chief.machines" => {
                self.mobile_chief_read(request, cx)
            }
            "chief.update" => self.mobile_chief_update(request, cx),
            "mono.emoji" => self.mobile_mono_emoji(request, cx),
            "mono.browserSettings" => self.mobile_browser_settings(request, cx),
            "mono.browserUpdate" => self.mobile_browser_update(request, cx),
            "vault.list" | "vault.add" | "vault.update" | "vault.remove" | "vault.reveal" => {
                self.mobile_vault(request, cx)
            }
            "mono.browserApprovals" | "mono.answerBrowserApproval" => {
                let answer = crate::mobile::browser_approvals::dispatch(
                    &request.device,
                    &method,
                    &request.params,
                );
                request.reply(answer);
            }
            "project.fileHighlight" => {
                let job = string(&request.params, "job").unwrap_or_default();
                let from = request.params["from"].as_u64().unwrap_or(0) as usize;
                let answer = project::file_highlight(&job, from, &request.device);
                request.reply(answer);
            }
            "project.gitAction" => self.mobile_git_action(request, cx),
            "chat.mentionedFile" => self.mobile_mentioned_file(request, cx),
            "file.prepare" => self.mobile_file_prepare(request, cx),
            "cloud.instances" | "cloud.startOptions" => cloud::dispatch_request(
                self,
                request,
                |_, request, result| request.reply(result),
                cx,
            ),
            method if method.starts_with("project.") => self.mobile_project(request, cx),
            _ => self.mobile_command(request, window, cx),
        }
    }

    /// `desktop.updateStatus` (a read) and `desktop.update` (Control only): the app's version
    /// and the update from the signed feed. An install answers first, then starts; see
    /// `shell::remote_update`.
    fn mobile_update(&mut self, request: Request, cx: &mut Context<Self>) {
        use super::remote_update::{Origin, Reply};
        use monocode_core::app_update::remote::{Mode, Request as Ask};
        let install = request.method == "desktop.update";
        // The host already refuses a read-only device; the app does not rely on it.
        if install && request.device.permission != policy::Permission::Control {
            return request.reply(Err(policy::Code::ReadOnly.failure()));
        }
        let ask = Ask {
            mode: if install { Mode::Install } else { Mode::Check },
            force: request.params["confirm"].as_bool().unwrap_or(false),
        };
        let name = self.mobile_device_name(&request.device.id);
        let task = self.remote_update(Origin::Device { name }, ask, cx);
        cx.spawn(async move |this, cx| match task.await {
            Ok(Reply { value, begin }) => {
                request.reply(Ok(value));
                if let Some(begin) = begin {
                    let _ = this.update(cx, |this, cx| this.remote_update_begin(begin, cx));
                }
            }
            Err(error) => request.reply(Err(Failure::from(error))),
        })
        .detach();
    }

    /// The name a paired device goes by, for notices on this computer.
    fn mobile_device_name(&self, device_id: &str) -> String {
        self.mobile
            .host
            .as_ref()
            .and_then(|host| {
                host.status()
                    .devices
                    .into_iter()
                    .find(|device| device.id == device_id)
            })
            .map(|device| device.name)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "A remote device".into())
    }

    /// `chat.mentionedFile`: a file the assistant mentioned in this conversation, read for a
    /// remote device. The rules (mention check first, tool evidence outside the device's
    /// projects, deny-list, budgets, paging) live in `monocode_core::mobile::mentioned_file`;
    /// this gathers what they judge against: the assistant and tool rows of the conversation
    /// (the open chat's, else the store's, and the older pages of a long Mono, newest first and
    /// only as far as the request needs), the session folder, the Mono's local project roots and
    /// the projects this device selected. The budget is counted before any of that is gathered,
    /// and the extracted evidence is kept for a short time so a page or an asset request of the
    /// same file does not scan the history again. It audits every call, success included, once.
    fn mobile_mentioned_file(&mut self, request: Request, cx: &mut Context<Self>) {
        use monocode_core::mobile::mentioned_file as mention;
        let conversation = string(&request.params, "conversationId").unwrap_or_default();
        let audited = MentionAudit {
            device: request.device.clone(),
            fingerprint: self.mobile_fingerprint(&request.device.id),
            conversation: conversation.clone(),
            path: string(&request.params, "path").unwrap_or_default(),
            asset: string(&request.params, "asset"),
            command_id: request.command_id.clone(),
        };
        let target = match self.mobile_target(&conversation, &request.device, cx) {
            Ok(target) => target,
            Err(error) => {
                audited.record(&Err(error.clone()), &audited.path, 0, None);
                return request.reply(Err(error));
            }
        };
        // Budget and shape first: a device over budget, or a malformed request, gathers nothing.
        if mention::budget::admit(&request.device.id).is_err() {
            let error = mention::budget::busy(&request.device.id, 0);
            audited.record(
                &Err(error.clone()),
                &audited.path,
                0,
                Some(mention::rule::BUDGET),
            );
            return request.reply(Err(error));
        }
        let parsed = match mention::Params::from_json(&request.params) {
            Ok(parsed) => parsed,
            Err(error) => {
                audited.record(
                    &Err(error.clone()),
                    &audited.path,
                    0,
                    Some(mention::rule::BAD_REQUEST),
                );
                return request.reply(Err(error));
            }
        };
        if matches!(target, Target::Chief) {
            let error = policy::Code::UnsupportedTarget.failure();
            audited.record(
                &Err(error.clone()),
                &audited.path,
                0,
                Some(mention::rule::FAILED),
            );
            return request.reply(Err(error));
        }
        let is_mono = matches!(target, Target::Mono(_));
        let (session, mono_projects) = match &target {
            Target::Session(id) => (Some(*id), Vec::new()),
            Target::Chief => (None, Vec::new()),
            Target::Mono(id) => {
                let mono = self
                    .monos
                    .as_ref()
                    .and_then(|m| m.read(cx).roster.get(id).cloned());
                (
                    mono.as_ref().and_then(|m| m.session_id),
                    mono.map(|m| m.projects).unwrap_or_default(),
                )
            }
        };
        let roots = crate::file_links::candidate_roots(None, &mono_projects);
        let device = request.device.clone();
        let projects: Vec<(String, String, bool)> = self
            .mobile_projects(cx)
            .into_iter()
            .map(|path| {
                let id = project_id(&path);
                let selected = in_selection(&device.projects, &id);
                (id, path, selected)
            })
            .collect();
        let private = locked(&self.store)
            .ok()
            .and_then(|store| store.data_dir().map(Path::to_path_buf));
        let store = self.store.clone();
        // The open chat's rows when its history is in memory, else the saved ones. Only what
        // the rules read is copied here; the extraction runs off the main thread.
        let key_conversation = conversation.clone();
        let live = self.with_live_snapshot(&target, &device, cx, |snapshot: &Snapshot| {
            Ok::<_, String>(Gathered::of(
                &key_conversation,
                snapshot.rows,
                snapshot.cwd,
                snapshot.exec_cwd,
                snapshot.history,
            ))
        });
        let saved = match live {
            Some(_) => None,
            None => Some(self.load_saved(&target, &device, cx)),
        };
        let params = request.params.clone();
        let key_conversation = conversation.clone();
        cx.spawn(async move |_, cx| {
            let gathered = match (live, saved) {
                (Some(live), _) => live,
                (None, Some(load)) => load.await.map(|saved| {
                    Gathered::of(
                        &key_conversation,
                        &saved.rows,
                        &saved.cwd,
                        saved.settings.execution_cwd(&saved.cwd),
                        saved.history,
                    )
                }),
                (None, None) => Err("Conversation is no longer available".to_owned()),
            };
            let call = match gathered {
                Ok(gathered) => {
                    let work = cx.background_executor().spawn(async move {
                        let projects: Vec<mention::Project> = projects
                            .iter()
                            .map(|(id, path, selected)| {
                                mention::Project::new(
                                    id,
                                    Path::new(path),
                                    *selected,
                                    DenyList::for_project(path),
                                )
                            })
                            .collect();
                        let Gathered {
                            source,
                            key,
                            project_cwd,
                            exec_cwd,
                            started,
                        } = gathered;
                        // A relative mention is read against what the desktop's click binds
                        // it to: a Mono's first local project, else the session's folder.
                        let cwd = roots.first().cloned().unwrap_or_else(|| exec_cwd.clone());
                        let roots = device_search_roots(&project_cwd, &exec_cwd, &roots, &projects);
                        // The session's creation time, when the database records it.
                        let created = session.and_then(|id| {
                            locked(&store).ok()?.session_created_at(id).ok().flatten()
                        });
                        let scene = Scene {
                            created,
                            exec_cwd: &exec_cwd,
                            project_cwd: &project_cwd,
                            mono: is_mono,
                        };
                        let (mut evidence, mut cursor) = match source {
                            EvidenceSource::Cached(evidence, cursor) => (*evidence, cursor),
                            EvidenceSource::Rows(rows, cursor) => {
                                (mention::Evidence::from_rows(&rows), cursor)
                            }
                        };
                        if let Some(started) = started {
                            evidence.note_started(started);
                        }
                        // A long Mono keeps its older turns in the store: read them newest
                        // first, and only until the file is accounted for.
                        let no_texts: [String; 0] = [];
                        // The request's candidates are worked out once, and each page is
                        // checked only for what it added.
                        let mut enough = {
                            let ctx = mention_context(&no_texts, &cwd, &roots, &projects, &scene);
                            mention::Sufficiency::new(&ctx, &parsed)
                        };
                        for _ in 0..100_000 {
                            let ctx = mention_context(&no_texts, &cwd, &roots, &projects, &scene);
                            if enough.check(&ctx, &evidence) {
                                break;
                            }
                            let (Some(session), Some(before)) = (session, cursor) else {
                                break;
                            };
                            let Ok(store) = locked(&store) else { break };
                            let Ok(page) = store.load_before(session, before, false) else {
                                break;
                            };
                            drop(store);
                            evidence.absorb_rows(&page.rows);
                            cursor = page.before.filter(|next| *next != before);
                        }
                        mention::evidence::remember(&key_conversation, key, &evidence, cursor);
                        let mut ctx = mention_context(&no_texts, &cwd, &roots, &projects, &scene);
                        ctx.evidence = Some(&evidence);
                        ctx.private_dirs = private.into_iter().collect();
                        mention::handle_admitted(&device.id, &params, &ctx)
                    });
                    work.await
                }
                Err(error) => mention::Call {
                    result: Err(error.into()),
                    rule: Some(mention::rule::FAILED),
                    path: audited.path.clone(),
                    asset: audited.asset.clone(),
                    bytes: 0,
                },
            };
            audited.record_call(&call);
            request.reply(call.result)
        })
        .detach();
    }

    /// `file.prepare`: opens a file through an end-to-end encrypted object in R2. The policy
    /// (Control may open any readable file, Read only inside the shared projects, the deny-list
    /// and symlink rules for both), the content hash, the key and the upload live in
    /// `monocode_core::mobile::mentioned_file::transfer`; this gathers the folder the
    /// conversation runs in (to read a relative path as the desktop's click does), the Mono's
    /// roots, the projects the device selected, and the web server's address. The call is
    /// audited once, success included, with a mark when a Control device opened a file outside
    /// its shared projects.
    fn mobile_file_prepare(&mut self, request: Request, cx: &mut Context<Self>) {
        use monocode_core::mobile::{file_transfer, mentioned_file as mention};
        let conversation = string(&request.params, "conversationId");
        let audited = TransferAudit {
            device: request.device.clone(),
            fingerprint: self.mobile_fingerprint(&request.device.id),
            conversation: conversation.clone(),
            command_id: request.command_id.clone(),
        };
        let Some((base, token)) = self.mobile.host.as_ref().and_then(file_transfer::endpoint)
        else {
            let error = audited.refuse(
                &request,
                "This desktop is not connected to the web server".into(),
                mention::rule::FAILED,
            );
            return request.reply(Err(error));
        };
        let Some(dir) = locked(&self.store)
            .ok()
            .and_then(|store| store.data_dir().map(Path::to_path_buf))
        else {
            let error = audited.refuse(&request, "No data folder".into(), mention::rule::FAILED);
            return request.reply(Err(error));
        };
        // The folder a relative path is read against: the conversation's, when one is named.
        let target = match conversation.as_deref().filter(|id| !id.is_empty()) {
            Some(id) => match self.mobile_target(id, &request.device, cx) {
                Ok(target) => Some(target),
                Err(error) => {
                    let error = audited.refuse(&request, error, mention::rule::FAILED);
                    return request.reply(Err(error));
                }
            },
            None => None,
        };
        if matches!(target, Some(Target::Chief)) {
            let error = audited.refuse(
                &request,
                policy::Code::UnsupportedTarget.failure(),
                mention::rule::FAILED,
            );
            return request.reply(Err(error));
        }
        let mono_projects = match &target {
            Some(Target::Mono(id)) => self
                .monos
                .as_ref()
                .and_then(|m| m.read(cx).roster.get(id).cloned())
                .map(|mono| mono.projects)
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let roots = crate::file_links::candidate_roots(None, &mono_projects);
        let is_mono = matches!(target, Some(Target::Mono(_)));
        let device = request.device.clone();
        let projects: Vec<(String, String, bool)> = self
            .mobile_projects(cx)
            .into_iter()
            .map(|path| {
                let id = project_id(&path);
                let selected = in_selection(&device.projects, &id);
                (id, path, selected)
            })
            .collect();
        let live = target.as_ref().and_then(|target| {
            self.with_live_snapshot(target, &device, cx, |snapshot: &Snapshot| {
                (snapshot.cwd.to_owned(), snapshot.exec_cwd.to_owned())
            })
        });
        let saved = match (&live, &target) {
            (None, Some(target)) => Some(self.load_saved(target, &device, cx)),
            _ => None,
        };
        let params = request.params.clone();
        let asked = request.params.clone();
        let failed = move |error: Failure| mention::transfer::TransferCall {
            result: Err(error),
            rule: Some(mention::rule::FAILED),
            path: string(&asked, "path").unwrap_or_default(),
            asset: string(&asked, "asset"),
            bytes: 0,
            outside_projects: false,
            reused: false,
        };
        cx.spawn(async move |_, _| {
            let folders = match (live, saved) {
                (Some(live), _) => Ok(live),
                (None, Some(load)) => load.await.map(|saved| {
                    let exec = saved.settings.execution_cwd(&saved.cwd).to_owned();
                    (saved.cwd.clone(), exec)
                }),
                (None, None) => Ok((String::new(), String::new())),
            };
            let call = match folders {
                Ok((project_cwd, exec_cwd)) => {
                    // Hashing and uploading block for as long as the file and the uplink take, and a second open of the
                    // same content waits for the first: that runs on a thread of its own (at most a few at a time, see
                    // `PrepareSlot`), never on the executor threads every other request of the app shares.
                    let (sender, receiver) = async_channel::bounded(1);
                    let work = move || {
                        let projects: Vec<mention::Project> = projects
                            .iter()
                            .map(|(id, path, selected)| {
                                mention::Project::new(
                                    id,
                                    Path::new(path),
                                    *selected,
                                    DenyList::for_project(path),
                                )
                            })
                            .collect();
                        let cwd = roots.first().cloned().unwrap_or_else(|| exec_cwd.clone());
                        let roots = device_search_roots(&project_cwd, &exec_cwd, &roots, &projects);
                        let scene = Scene {
                            created: None,
                            exec_cwd: &exec_cwd,
                            project_cwd: &project_cwd,
                            mono: is_mono,
                        };
                        let no_texts: [String; 0] = [];
                        let mut ctx = mention_context(&no_texts, &cwd, &roots, &projects, &scene);
                        ctx.private_dirs = vec![dir.clone()];
                        let keys = file_transfer::keystore::KeyStore::shared(&dir);
                        let store = file_transfer::HttpStore {
                            base: &base,
                            token: &token,
                        };
                        mention::transfer::handle(&device, &params, &ctx, &store, &keys)
                    };
                    let started = std::thread::Builder::new()
                        .name("file-prepare".into())
                        .spawn(move || {
                            let _ = sender.send_blocking(work());
                        });
                    match started {
                        Ok(_) => match receiver.recv().await {
                            Ok(call) => call,
                            Err(_) => failed("The file could not be prepared".into()),
                        },
                        Err(_) => failed("The file could not be prepared".into()),
                    }
                }
                Err(error) => failed(error.into()),
            };
            audited.record(&call);
            request.reply(call.result)
        })
        .detach();
    }

    /// Project reads run on the background executor against a checked root.
    fn mobile_project(&mut self, request: Request, cx: &mut Context<Self>) {
        let params = request.params.clone();
        let method = request.method.clone();
        // A file read writes one audit line, here, with the path and however
        // it ended: a refusal before the read counts too.
        let file_read = (method == "project.file").then(|| FileRead {
            device: request.device.clone(),
            fingerprint: self.mobile_fingerprint(&request.device.id),
            project: string(&params, "projectId"),
            path: string(&params, "path").unwrap_or_default(),
            command_id: request.command_id.clone(),
        });
        let project = string(&params, "projectId").unwrap_or_default();
        let cwd = self.mobile_project_path(&project, &request.device, cx);
        let cwd = match cwd {
            Ok(cwd) => cwd,
            Err(error) => {
                if let Some(read) = file_read {
                    read.record(&Err(error.clone()));
                }
                return request.reply(Err(error));
            }
        };
        let owner = project::JobOwner {
            device: request.device.id.clone(),
            project,
        };
        let work = cx.background_executor().spawn(async move {
            let cwd = PathBuf::from(cwd);
            let worktree = params["worktreePath"].as_str();
            let path = string(&params, "path").unwrap_or_default();
            // Every remote device: defaults plus this project's extra patterns.
            let deny = DenyList::for_project(&cwd.to_string_lossy());
            match method.as_str() {
                "project.worktrees" => project::worktrees(&cwd),
                "project.changes" => {
                    project::changes(&project::resolve_root(&cwd, worktree)?, worktree, &deny)
                }
                "project.files" => {
                    project::files(&project::resolve_root(&cwd, worktree)?, &path, &deny)
                }
                "project.file" => project::file(
                    &project::resolve_root(&cwd, worktree)?,
                    &path,
                    &deny,
                    &owner,
                ),
                "project.search" => project::search(
                    &project::resolve_root(&cwd, worktree)?,
                    params["query"].as_str().unwrap_or_default(),
                    &deny,
                ),
                "project.git" => project::git(&project::resolve_root(&cwd, worktree)?),
                _ => Err("Unsupported mobile operation".into()),
            }
        });
        cx.spawn(async move |_, _| {
            let result = work.await;
            // The deny-list has answered by now: record the path with its outcome.
            if let Some(read) = file_read {
                read.record(&result);
            }
            request.reply(result)
        })
        .detach();
    }

    /// Staging, committing, pushing and pull requests, as the Changes panel
    /// runs them. A slow action keeps running; the phone asks again with the
    /// same command ID until it is done. A success is kept and never reruns. A
    /// failure is answered once; asking again after that tries again, past the
    /// commit and push already made.
    fn mobile_git_action(&mut self, request: Request, cx: &mut Context<Self>) {
        let signature = request.params.to_string();
        let job = self.mobile.git_jobs.get(&request.command_id);
        if job.is_some_and(|job| job.signature != signature) {
            return request.reply(Err(
                "Command ID was already used with different input".into()
            ));
        }
        let result = match job {
            Some(job) if !job.failure_heard => job.result.clone(),
            _ => {
                let progress = job.map(|job| job.progress.clone()).unwrap_or_default();
                let new = job.is_none();
                let cwd = match self.mobile_project_path(
                    &string(&request.params, "projectId").unwrap_or_default(),
                    &request.device,
                    cx,
                ) {
                    Ok(cwd) => cwd,
                    Err(error) => return request.reply(Err(error)),
                };
                let result = Arc::new(Mutex::new(None));
                let slot = result.clone();
                let done_so_far = progress.clone();
                let params = request.params.clone();
                let chosen = cx
                    .try_global::<crate::settings::Preferences>()
                    .and_then(|p| p.background_text_model());
                cx.background_executor()
                    .spawn(async move {
                        let deny = DenyList::for_project(&cwd);
                        let cwd = PathBuf::from(cwd);
                        let outcome = project::resolve_root(&cwd, params["worktreePath"].as_str())
                            .and_then(|root| {
                                let mut progress = done_so_far
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                project::git_action(&root, &params, chosen, &deny, &mut progress)
                            });
                        if let Ok(mut slot) = slot.lock() {
                            *slot = Some(outcome);
                        }
                    })
                    .detach();
                if new {
                    if self.mobile.git_jobs.len() >= MAX_GIT_JOBS
                        && let Some(oldest) = self.mobile.git_order.pop_front()
                    {
                        self.mobile.git_jobs.remove(&oldest);
                    }
                    self.mobile.git_order.push_back(request.command_id.clone());
                }
                self.mobile.git_jobs.insert(
                    request.command_id.clone(),
                    GitJob {
                        signature,
                        result: result.clone(),
                        progress,
                        failure_heard: false,
                    },
                );
                result
            }
        };
        cx.spawn(async move |this, cx| {
            let deadline = cx.background_executor().now() + GIT_ACTION_WAIT;
            loop {
                let done = result.lock().ok().and_then(|slot| slot.clone());
                if let Some(done) = done {
                    let heard = done.is_err() && !request.is_abandoned();
                    // The Changes panel and badges read the new state too.
                    let _ = this.update(cx, |this, cx| {
                        if heard
                            && let Some(job) = this.mobile.git_jobs.get_mut(&request.command_id)
                            && Arc::ptr_eq(&job.result, &result)
                        {
                            job.failure_heard = true;
                        }
                        this.sync_git(cx)
                    });
                    return request.reply(done);
                }
                if cx.background_executor().now() >= deadline {
                    return request.reply(Ok(json!({"pending": true})));
                }
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
        })
        .detach();
    }

    /// A conversation as the phone shows it: its latest turns, or a page of
    /// older ones before a turn it already has.
    fn mobile_read(&mut self, request: Request, cx: &mut Context<Self>) {
        let conversation = string(&request.params, "conversationId").unwrap_or_default();
        let target = match self.mobile_target(&conversation, &request.device, cx) {
            Ok(target) => target,
            Err(error) => return request.reply(Err(error)),
        };
        let older = request.method == "conversation.older";
        let before = string(&request.params, "before").unwrap_or_default();
        let limit = (request.params["limit"]
            .as_u64()
            .unwrap_or(DEFAULT_TAIL as u64) as usize)
            .clamp(1, MAX_PAGE);
        // Before a turn of an older page the phone already holds: the store
        // has the rest.
        if older && let Some((cursor, at)) = page_turn(&before) {
            return self.mobile_older_page(request, &target, cursor, Some(at), limit, cx);
        }
        let page = move |snapshot: &Snapshot| -> Result<Read, String> {
            let source = snapshot.source();
            let ids = turns::turn_ids(&source);
            if older {
                let (start, end, more) = watch::before(&ids, &before, limit)?;
                // At the top of the loaded rows; a long Mono keeps the rest in
                // the store.
                if start == end
                    && let Some(cursor) = snapshot.history
                {
                    return Ok(Read::Page(cursor));
                }
                return Ok(Read::Done(json!({
                    "turns": turns::build(&source, start..end),
                    "older": more || snapshot.history.is_some(),
                })));
            }
            let start = ids.len().saturating_sub(READ_TURNS);
            Ok(Read::Done(json!({
                "id": conversation,
                "messages": turns::messages(snapshot.rows),
                "turns": turns::build(&source, start..ids.len()),
                "busy": snapshot.busy,
                "usageLimit": snapshot.usage_limit,
                "older": start > 0 || snapshot.history.is_some(),
                "question": snapshot.question,
            })))
        };
        let fields = if older {
            Map::new()
        } else {
            self.mobile_open_queue(&target, cx);
            self.mobile_read_fields(&target, &request.device, cx)
        };
        match self.with_live_snapshot(&target, &request.device, cx, &page) {
            Some(Ok(Read::Done(value))) => request.reply(Ok(merge_fields(value, fields))),
            Some(Ok(Read::Page(cursor))) => {
                self.mobile_older_page(request, &target, cursor, None, limit, cx)
            }
            Some(Err(error)) => request.reply(Err(error.into())),
            None => {
                let load = self.load_saved(&target, &request.device, cx);
                cx.spawn(async move |this, cx| {
                    match load.await.and_then(|saved| page(&saved_snapshot(&saved))) {
                        Ok(Read::Done(value)) => request.reply(Ok(merge_fields(value, fields))),
                        Ok(Read::Page(cursor)) => {
                            let _ = this.update(cx, |this, cx| {
                                this.mobile_older_page(request, &target, cursor, None, limit, cx)
                            });
                        }
                        Err(error) => request.reply(Err(error.into())),
                    }
                })
                .detach();
            }
        }
    }

    /// The cloud and approval fields a conversation read adds for a session.
    fn mobile_read_fields(
        &self,
        target: &Target,
        device: &DeviceContext,
        cx: &App,
    ) -> Map<String, Value> {
        if matches!(target, Target::Chief) {
            let mut fields = Map::new();
            if let Some(chief) = &self.mobile.chief_web {
                fields.insert("chief".into(), chief.clone());
            }
            return fields;
        }
        let mut fields = Map::new();
        if let Target::Session(id) = target {
            fields = cloud::read_fields(self, *id, device, cx);
            fields.extend(approvals::read_fields(self, *id, device, cx));
        }
        self.mobile_queue_field(target, device, &mut fields, cx);
        fields
    }

    /// The cloud and approval fields a watch frame adds for a session.
    fn mobile_frame_fields(&self, target: &Target, device: &DeviceContext, cx: &App) -> Value {
        if matches!(target, Target::Chief) {
            return match &self.mobile.chief_web {
                Some(chief) => json!({"chief": chief}),
                None => Value::Null,
            };
        }
        let mut fields = Map::new();
        if let Target::Session(id) = target {
            fields = cloud::frame_fields(self, *id, device, cx);
            fields.extend(approvals::frame_fields(self, *id, device, cx));
        }
        self.mobile_queue_field(target, device, &mut fields, cx);
        Value::Object(fields)
    }

    /// Turns from the store page at `cursor`, above the loaded rows: before
    /// its turn starting at row `before`, or with none its newest. Their IDs
    /// name the page, so the turns the phone has keep theirs.
    fn mobile_older_page(
        &mut self,
        request: Request,
        target: &Target,
        cursor: i64,
        before: Option<usize>,
        limit: usize,
        cx: &mut Context<Self>,
    ) {
        let device = request.device.clone();
        let device = &device;
        let (session, name) = match target {
            Target::Session(id) => (Some(*id), None),
            Target::Mono(mono) => {
                let found = self.monos.as_ref().and_then(|m| {
                    let mono = m.read(cx).roster.get(mono)?;
                    Some((mono.session_id, mono.label()))
                });
                (found.as_ref().and_then(|f| f.0), found.map(|f| f.1))
            }
            Target::Chief => {
                let found = self
                    .monos
                    .as_ref()
                    .map(|m| (m.read(cx).chief_session(), m.read(cx).chief_label()));
                (found.as_ref().and_then(|f| f.0), found.map(|f| f.1))
            }
        };
        let Some(session) = session else {
            return request.reply(Ok(json!({"turns": [], "older": false})));
        };
        // Drawn as the loaded turns are, from the open chat or the summary.
        let look = self
            .with_live_snapshot(target, device, cx, |s| PageLook {
                emoji: s.emoji.clone(),
                mono: s.mono.clone(),
                launches: s.launches.clone(),
                chief_relays: s.chief_relays.clone(),
                chief: s.chief,
                cwd: s.cwd.to_owned(),
                harness: s.harness.to_owned(),
                model: s.model.clone(),
            })
            .unwrap_or_else(|| {
                let summary = self.session_summaries.get(&session);
                PageLook {
                    emoji: match target {
                        Target::Mono(mono) => self
                            .monos
                            .as_ref()
                            .and_then(|m| m.read(cx).mobile_emoji_source(mono, cx)),
                        Target::Chief => self.monos.as_ref().and_then(|m| {
                            m.read(cx).mobile_emoji_source(crate::monos::CHIEF_ID, cx)
                        }),
                        Target::Session(_) => None,
                    },
                    mono: name,
                    launches: self.mobile_launches(target, device, cx),
                    chief_relays: self.mobile_chief_relays(target, cx),
                    chief: matches!(target, Target::Chief),
                    cwd: summary.map(|s| s.cwd.clone()).unwrap_or_default(),
                    harness: summary.map(|s| s.provider.clone()).unwrap_or_default(),
                    model: None,
                }
            });
        let store = self.store.clone();
        let work = cx.background_executor().spawn(async move {
            let store = locked(&store)?;
            older_page(&store, session, cursor, before, limit, look)
        });
        cx.spawn(async move |_, _| request.reply(work.await))
            .detach();
    }

    /// Runs `f` on the open chat's transcript when its history is in memory.
    fn with_live_snapshot<T>(
        &self,
        target: &Target,
        device: &DeviceContext,
        cx: &App,
        f: impl FnOnce(&Snapshot) -> T,
    ) -> Option<T> {
        let (view, mono, emoji) = match target {
            Target::Session(id) => (self.sessions.get(id)?.clone(), None, None),
            Target::Chief => {
                let manager = self.monos.as_ref()?.read(cx);
                (
                    manager.chief_chat()?.clone(),
                    Some(manager.chief_label()),
                    manager.mobile_emoji_source(crate::monos::CHIEF_ID, cx),
                )
            }
            Target::Mono(id) => {
                let manager = self.monos.as_ref()?.read(cx);
                let name = manager.roster.get(id).map(|m| m.label());
                (
                    manager.open_chat(id)?,
                    name,
                    manager.mobile_emoji_source(id, cx),
                )
            }
        };
        let chat = view.read(cx);
        if !chat.history_loaded() {
            return None;
        }
        // Built for every streamed frame, so only once there's history to show.
        let launches = self.mobile_launches(target, device, cx);
        let chief_relays = self.mobile_chief_relays(target, cx);
        let chief = matches!(target, Target::Chief);
        let waiting = match chat.mobile_waiting(cx) {
            Some(crate::conversation::MobileWaiting::Approval) => Some("Waiting for approval"),
            Some(crate::conversation::MobileWaiting::Question) => Some("Waiting for answers"),
            None => None,
        };
        let snapshot = Snapshot {
            usage_limit: chat.mobile_usage_limit(cx),
            rows: chat.transcript.read(cx).source_rows(),
            turns: &chat.settings.turns,
            cwd: &chat.summary.cwd,
            exec_cwd: chat.execution_cwd(),
            harness: &chat.summary.provider,
            model: chat.mobile_model().map(str::to_owned),
            busy: chat.busy,
            waiting,
            mono,
            pending: chat.mobile_pending(cx),
            launches: &launches,
            emoji,
            chief_relays: &chief_relays,
            chief,
            question: chat.mobile_question(cx),
            history: chat.transcript.read(cx).older_history_cursor(),
        };
        Some(f(&snapshot))
    }

    fn load_saved(
        &self,
        target: &Target,
        device: &DeviceContext,
        cx: &mut Context<Self>,
    ) -> Task<Result<Arc<Saved>, String>> {
        let (id, mono, emoji) = match target {
            Target::Session(id) => (Some(*id), None, None),
            Target::Chief => {
                let manager = self.monos.as_ref().map(|m| m.read(cx));
                (
                    manager.and_then(|m| m.chief_session()),
                    manager.map(|m| m.chief_label()),
                    manager.and_then(|m| m.mobile_emoji_source(crate::monos::CHIEF_ID, cx)),
                )
            }
            Target::Mono(mono) => {
                let manager = self.monos.as_ref().map(|m| m.read(cx));
                let found = manager.and_then(|m| m.roster.get(mono));
                (
                    found.and_then(|m| m.session_id),
                    found.map(|m| m.label()),
                    manager.and_then(|m| m.mobile_emoji_source(mono, cx)),
                )
            }
        };
        let summary = id.and_then(|id| self.session_summaries.get(&id).cloned());
        let launches = self.mobile_launches(target, device, cx);
        let chief_relays = self.mobile_chief_relays(target, cx);
        let chief = matches!(target, Target::Chief);
        let store = self.store.clone();
        cx.background_executor().spawn(async move {
            let Some(id) = id else {
                // A Mono that has not talked yet.
                return Ok(Arc::new(Saved {
                    id: 0,
                    settings: Settings::default(),
                    rows: Vec::new(),
                    harness: String::new(),
                    cwd: String::new(),
                    history: None,
                    mono,
                    launches,
                    emoji,
                    chief_relays,
                    chief,
                }));
            };
            let store = locked(&store)?;
            let rows = store.load(id)?.rows;
            let history = store.history_before(id)?;
            let settings = store.agent_settings(id)?.unwrap_or_default();
            let (harness, cwd) = match summary {
                Some(summary) => (summary.provider, summary.cwd),
                None => store
                    .sessions()?
                    .into_iter()
                    .find(|s| s.id == id)
                    .map(|s| (s.provider, s.cwd))
                    .ok_or("Session is no longer available")?,
            };
            Ok(Arc::new(Saved {
                id,
                settings,
                rows,
                harness,
                cwd,
                history,
                mono,
                launches,
                emoji,
                chief_relays,
                chief,
            }))
        })
    }

    // MARK: watches

    fn start_mobile_watch(&mut self, start: WatchStart, cx: &mut Context<Self>) {
        let target = match self.mobile_target(&start.conversation_id, &start.device, cx) {
            Ok(target) => target,
            Err(error) => return start.accept(Err(error)),
        };
        let id = start.id.clone();
        let opened = target.clone();
        self.mobile.watches.insert(
            id,
            Watch {
                target,
                tail: (start.tail.unwrap_or(DEFAULT_TAIL as u64) as usize).clamp(1, MAX_PAGE),
                from: start.from.clone(),
                incremental: start.incremental,
                device: start.device.clone(),
                baseline: None,
                saved: None,
                loading: false,
                observed: None,
                _observers: Vec::new(),
            },
        );
        start.accept(Ok(()));
        self.mobile_open_queue(&opened, cx);
        // The phone waits for its first frame; send it straight away.
        self.push_mobile_watches(cx);
    }

    fn schedule_mobile_push(&mut self, cx: &mut Context<Self>) {
        if self.mobile.push_scheduled || self.mobile.watches.is_empty() {
            return;
        }
        self.mobile.push_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PUSH_INTERVAL).await;
            let _ = this.update(cx, |this, cx| {
                this.mobile.push_scheduled = false;
                this.push_mobile_watches(cx);
            });
        })
        .detach();
    }

    /// Follows the chat a watch shows, so each change becomes a frame.
    fn observe_mobile_watch(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(watch) = self.mobile.watches.get(id) else {
            return;
        };
        let view = match &watch.target {
            Target::Session(session) => self.sessions.get(session).cloned(),
            Target::Mono(mono) => self.monos.as_ref().and_then(|m| m.read(cx).open_chat(mono)),
            Target::Chief => self
                .monos
                .as_ref()
                .and_then(|m| m.read(cx).chief_chat().cloned()),
        };
        let Some(view) = view else {
            return;
        };
        if watch.observed == Some(view.entity_id()) {
            return;
        }
        let transcript = view.read(cx).transcript.clone();
        let observers = vec![
            cx.observe(&view, |this, _, cx| this.schedule_mobile_push(cx)),
            cx.observe(&transcript, |this, _, cx| this.schedule_mobile_push(cx)),
        ];
        if let Some(watch) = self.mobile.watches.get_mut(id) {
            watch.observed = Some(view.entity_id());
            watch._observers = observers;
        }
    }

    pub(super) fn push_mobile_watches(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.mobile.host.clone() else {
            return;
        };
        let ids: Vec<String> = self.mobile.watches.keys().cloned().collect();
        let mut again = false;
        for id in ids {
            self.observe_mobile_watch(&id, cx);
            let Some(watch) = self.mobile.watches.get(&id) else {
                continue;
            };
            let target = watch.target.clone();
            let device = watch.device.clone();
            let (tail, from, incremental) = (watch.tail, watch.from.clone(), watch.incremental);
            let frame = |snapshot: &Snapshot| {
                let source = snapshot.source();
                let ids = turns::turn_ids(&source);
                let (start, from, older) = watch::window(&ids, from.as_deref(), tail);
                // Turns above the loaded rows are older history too.
                let older = older || snapshot.history.is_some();
                let built = turns::build(&source, start..ids.len());
                (
                    from,
                    older,
                    built,
                    snapshot.busy,
                    snapshot.question.clone(),
                    snapshot.usage_limit.clone(),
                )
            };
            let built = match self.with_live_snapshot(&target, &device, cx, frame) {
                Some(built) => built,
                None => match watch.saved.clone() {
                    Some(saved) => frame(&saved_snapshot(&saved)),
                    None => {
                        self.load_mobile_watch(&id, cx);
                        continue;
                    }
                },
            };
            let Some(watch) = self.mobile.watches.get_mut(&id) else {
                continue;
            };
            let (from, older, built, busy, question, usage_limit) = built;
            watch.from = from;
            let extra = self.mobile_frame_fields(&target, &device, cx);
            let Some(watch) = self.mobile.watches.get_mut(&id) else {
                continue;
            };
            let Some((update, baseline)) = watch::update(
                watch.baseline.as_ref(),
                busy,
                older,
                &question,
                &built,
                incremental,
                &usage_limit,
                &extra,
            ) else {
                continue;
            };
            match host.push(&id, update) {
                Ok(()) => watch.baseline = Some(baseline),
                // The phone is behind; the next push sends from the old baseline.
                Err(Push::Busy) => again = true,
                Err(Push::Gone) => {
                    self.mobile.watches.remove(&id);
                }
            }
        }
        if again {
            self.schedule_mobile_push(cx);
        }
    }

    /// A watched session that is not open is read from disk once.
    fn load_mobile_watch(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(watch) = self.mobile.watches.get_mut(id) else {
            return;
        };
        if watch.loading {
            return;
        }
        watch.loading = true;
        let target = watch.target.clone();
        let device = watch.device.clone();
        let load = self.load_saved(&target, &device, cx);
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let result = load.await;
            let _ = this.update(cx, |this, cx| {
                let Some(watch) = this.mobile.watches.get_mut(&id) else {
                    return;
                };
                watch.loading = false;
                match result {
                    Ok(saved) => {
                        let limited = saved.settings.usage_limit.is_some();
                        let target = watch.target.clone();
                        watch.saved = Some(saved);
                        // A limited conversation needs the desktop clock even when
                        // first opened from a phone: reset labels and eligibility
                        // must advance without another transcript row arriving.
                        if limited {
                            let view = match target {
                                Target::Session(session) => this.ensure_session(session, cx),
                                Target::Mono(mono) => this
                                    .monos
                                    .clone()
                                    .and_then(|m| m.update(cx, |m, cx| m.mobile_chat(&mono, cx))),
                                Target::Chief => None,
                            };
                            if let Some(view) = view {
                                view.update(cx, |v, cx| v.load(cx));
                            }
                        }
                        this.push_mobile_watches(cx);
                    }
                    Err(error) => {
                        if let Some(host) = &this.mobile.host {
                            let _ = host.push(&id, json!({"error": error}));
                        }
                        this.mobile.watches.remove(&id);
                    }
                }
            });
        })
        .detach();
    }

    // MARK: commands

    /// Remembers a command that started, dropping the oldest past the limit.
    fn keep_pending_receipt(&mut self, command_id: &str, signature: String) {
        if self.mobile.receipts.len() >= MAX_RECEIPTS
            && let Some(oldest) = self.mobile.receipt_order.pop_front()
        {
            self.mobile.receipts.remove(&oldest);
        }
        self.mobile.receipt_order.push_back(command_id.to_owned());
        self.mobile
            .receipts
            .insert(command_id.to_owned(), Receipt::Pending(signature));
    }

    /// How a started command ended. A success is kept; a failure may be retried under the same ID,
    /// so nothing of it stays.
    fn settle_receipt(
        &mut self,
        command_id: &str,
        signature: String,
        result: &Result<Value, Failure>,
    ) {
        match result {
            Ok(_) => {
                let done = Receipt::Done(signature, result.clone());
                // Dropped as the oldest while it ran: it takes a place again.
                if self
                    .mobile
                    .receipts
                    .insert(command_id.to_owned(), done)
                    .is_none()
                {
                    self.mobile.receipt_order.push_back(command_id.to_owned());
                }
            }
            Err(_) => {
                self.mobile.receipts.remove(command_id);
                self.mobile.receipt_order.retain(|held| held != command_id);
            }
        }
    }

    fn mobile_command(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        let signature = json!([request.method, request.params]).to_string();
        match self.mobile.receipts.get(&request.command_id) {
            Some(Receipt::Pending(seen) | Receipt::Done(seen, _)) if *seen != signature => {
                return request.reply(Err(
                    "Command ID was already used with different input".into()
                ));
            }
            Some(Receipt::Done(_, result)) => return request.reply(result.clone()),
            Some(Receipt::Pending(_)) if request.method == "mono.reset" => {
                // The phone sent it again while it runs: it gets the same answer.
                self.mobile
                    .joined
                    .entry(request.command_id.clone())
                    .or_default()
                    .push(request);
                return;
            }
            Some(Receipt::Pending(_)) => {
                return request.reply(Err(policy::Code::InProgress.failure()));
            }
            None => {}
        }
        self.keep_pending_receipt(&request.command_id, signature.clone());
        let command = request.command_id.clone();
        let finish = move |this: &mut Shell, request: Request, result: Result<Value, Failure>| {
            this.settle_receipt(&command, signature.clone(), &result);
            for repeat in this.mobile.joined.remove(&command).unwrap_or_default() {
                repeat.reply(result.clone());
            }
            request.reply(result);
        };
        if matches!(
            request.method.as_str(),
            "session.start" | "conversation.send"
        ) && let Err(error) = self.mobile_guard_prefixed_mode(&request)
        {
            return finish(self, request, Err(error));
        }
        match request.method.as_str() {
            "mono.reset" => self.mobile_mono_reset(request, finish, cx),
            "session.start" => self.mobile_start(request, finish, cx),
            "conversation.send" => self.mobile_send(request, finish, cx),
            "conversation.waitingEdit"
            | "conversation.waitingRemove"
            | "conversation.waitingSend" => {
                let result = self.mobile_queue_command(&request, cx);
                finish(self, request, result);
            }
            "sessions.handoff" => self.mobile_handoff(request, finish, cx),
            "chief.proposal.send" | "chief.proposal.edit" | "chief.proposal.cancel" => {
                self.mobile_chief_command(request, finish, cx)
            }
            "session.answerApproval" => {
                let result = approvals::dispatch(
                    self,
                    &request.device,
                    &request.command_id,
                    &request.params,
                    cx,
                );
                finish(self, request, result);
            }
            "cloud.moveToLocal" => {
                // Opening the desktop's confirmation needs the window.
                let result =
                    cloud::move_to_local(self, &request.device, &request.params, window, cx);
                finish(self, request, result);
            }
            method if method.starts_with("cloud.") => {
                cloud::dispatch_request(self, request, finish, cx)
            }
            method if folders::METHODS.contains(&method) => {
                let result = self.mobile_folder_command(
                    &request.device,
                    &request.method,
                    &request.params,
                    cx,
                );
                if result.is_ok() {
                    self.publish_mobile_catalog(cx);
                }
                finish(self, request, result);
            }
            "commands.run" => {
                let result = self.mobile_run_command(&request.device, &request.params, cx);
                self.mobile_audit_command(&request, &result);
                finish(self, request, result);
            }
            _ => {
                let result = self.mobile_session_command(
                    &request.device,
                    &request.method,
                    &request.params,
                    window,
                    cx,
                );
                finish(self, request, result);
            }
        }
    }

    /// The folders the sidebar keeps for a project path (matched like the
    /// catalog matches a session's folder: by path key).
    pub(super) fn groups_of_project(&self, path: &str) -> monocode_core::session_groups::Groups {
        self.groups_key_of_project(path)
            .and_then(|key| self.groups.get(&key).cloned())
            .unwrap_or_default()
    }

    fn groups_key_of_project(&self, path: &str) -> Option<String> {
        // The key the sidebar saves under, else the smallest key of the same path.
        if self.groups.contains_key(path) {
            return Some(path.to_owned());
        }
        let key = monocode_core::files::path_key(path);
        self.groups
            .keys()
            .filter(|candidate| monocode_core::files::path_key(candidate) == key)
            .min()
            .cloned()
    }

    /// `folder.create`, `folder.rename`, `folder.move` and `folder.delete`: the
    /// sidebar's own folder edits (`Groups`), applied to the project the device
    /// names. The project and every session must be in the device's selection
    /// and the sessions must belong to that project. The change is applied and
    /// saved through the queue the sidebar uses, so the desktop list refreshes
    /// and a later desktop save cannot overwrite it.
    fn mobile_folder_command(
        &mut self,
        device: &DeviceContext,
        method: &str,
        params: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, Failure> {
        let request = folders::parse(method, params)?;
        let path = self.mobile_project_path(&request.project_id, device, cx)?;
        // Only sessions the catalog lists are the device's to file: not archived or hidden ones.
        let listed: HashSet<i64> = self
            .mobile_catalog_sessions(&self.mobile_projects(cx), cx)
            .iter()
            .map(|entry| entry.id)
            .collect();
        let session_of = |this: &Self, conversation: &str| -> Result<i64, Failure> {
            let session = match this.mobile_target(conversation, device, cx)? {
                Target::Session(id) => id,
                Target::Mono(_) | Target::Chief => {
                    return Err(policy::Code::UnsupportedTarget.failure());
                }
            };
            if this.mobile_session_project(session, cx).as_deref() != Some(&request.project_id) {
                return Err("Session is not in this project".into());
            }
            if !listed.contains(&session) {
                return Err("Session is no longer available".into());
            }
            Ok(session)
        };
        let op = match &request.kind {
            folders::Kind::Create {
                conversation_ids,
                name,
            } => folders::Op::Create {
                sessions: conversation_ids
                    .iter()
                    .map(|id| session_of(self, id))
                    .collect::<Result<_, _>>()?,
                name: name.clone(),
                id: monocode_core::mono::new_id(),
            },
            folders::Kind::Rename { folder_id, name } => folders::Op::Rename {
                folder: folder_id.clone(),
                name: name.clone(),
            },
            folders::Kind::Move {
                conversation_id,
                folder_id,
            } => folders::Op::Move {
                session: session_of(self, conversation_id)?,
                folder: folder_id.clone(),
            },
            folders::Kind::Delete { folder_id } => folders::Op::Delete {
                folder: folder_id.clone(),
            },
        };
        let key = self.groups_key_of_project(&path).unwrap_or(path);
        let mut groups = self.groups.get(&key).cloned().unwrap_or_default();
        let reply = folders::apply(&mut groups, op)?;
        self.groups.insert(key.clone(), groups.clone());
        self.store_write("save folders", cx, move |store| {
            store.save_groups(&key, &groups)
        });
        self.invalidate_chrome(cx);
        cx.notify();
        Ok(reply)
    }

    fn mobile_session_command(
        &mut self,
        device: &DeviceContext,
        method: &str,
        params: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, Failure> {
        let conversation = string(params, "conversationId").unwrap_or_default();
        let target = self.mobile_target(&conversation, device, cx)?;
        let reply = json!({"sessionId": conversation});
        // The Chief's chat is changed only through its own methods and `conversation.send`.
        if matches!(target, Target::Chief) {
            return Err(policy::Code::UnsupportedTarget.failure());
        }
        match (method, &target) {
            ("session.cancel", Target::Session(id)) => {
                if let Some(view) = self.sessions.get(id) {
                    view.update(cx, |v, cx| v.stop_if_busy(cx));
                }
                Ok(reply)
            }
            ("session.cancel", Target::Mono(mono)) => {
                if let Some(chat) = self.monos.as_ref().and_then(|m| m.read(cx).open_chat(mono)) {
                    chat.update(cx, |v, cx| v.stop_if_busy(cx));
                }
                Ok(reply)
            }
            ("session.resumeUsage" | "session.resumeUsageAtReset", target) => {
                let automatic = if method == "session.resumeUsageAtReset" {
                    Some(
                        params["enabled"]
                            .as_bool()
                            .ok_or("Choose whether to resume at reset")?,
                    )
                } else {
                    None
                };
                let view = match target {
                    Target::Session(id) => self.ensure_session(*id, cx),
                    Target::Mono(mono) => self
                        .monos
                        .clone()
                        .and_then(|m| m.update(cx, |m, cx| m.mobile_chat(mono, cx))),
                    Target::Chief => None,
                }
                .ok_or("This conversation is still opening on desktop; try again")?;
                // Resuming runs a turn: on a cloud conversation it wakes a stopped instance, so it
                // follows the same consent, rate limit and live-link rules as a send.
                let wake = match target {
                    Target::Session(id) => {
                        cloud::before_resume_usage(self, device, *id, params, cx)?
                    }
                    Target::Mono(_) | Target::Chief => false,
                };
                view.update(cx, |v, cx| {
                    v.mobile_resume_usage(&params["token"], automatic, wake, cx)
                })?;
                Ok(reply)
            }
            ("session.configure", target) => {
                let access = match target {
                    Target::Mono(_) => mono_remote_access(device, params)?,
                    _ => remote_access(params)?,
                };
                let view = match target {
                    Target::Session(id) => self.ensure_session(*id, cx),
                    Target::Mono(mono) => self
                        .monos
                        .clone()
                        .and_then(|m| m.update(cx, |m, cx| m.mobile_chat(mono, cx))),
                    Target::Chief => None,
                }
                .ok_or("This conversation is still opening on desktop; try again")?;
                let model = match (
                    string(params, "harness").as_deref().and_then(Kind::parse),
                    string(params, "model"),
                ) {
                    (Some(kind), Some(model)) if model.len() <= 256 => {
                        Some((kind, monocode_core::store::native_model(&model, kind.id())))
                    }
                    _ => None,
                };
                let settings = model_settings(params);
                // The 400K / 1M pick for this chat. Checked before anything changes, so a bad id applies nothing.
                let compact_window = match params.get("compactWindow") {
                    None | Some(Value::Null) => None,
                    Some(value) => Some(
                        value
                            .as_str()
                            .and_then(monocode_core::context::CompactWindow::from_id)
                            .ok_or("Choose 400K or 1M for the compact window")?,
                    ),
                };
                // Only an explicit pick (`switchAccount`) moves the account: the web
                // resends its cached account with every change, and a stale one must
                // not switch the chat back. The pick is checked against the provider
                // the turn will use, and the busy check runs, before anything changes.
                let kind = model
                    .as_ref()
                    .map(|(kind, _)| *kind)
                    .unwrap_or_else(|| Kind::from_id(&view.read(cx).summary.provider));
                // A pick that moves the chat to another provider is refused up front while a
                // handoff or a last-turn edit is running: nothing else in the request applies.
                if let Some((kind, _)) = &model {
                    view.read(cx).mobile_model_ready(*kind)?;
                }
                let account = mobile_account_pick(kind, params, cx)?;
                if let Some(profile) = &account {
                    view.read(cx).mobile_account_ready(&profile.id)?;
                }
                view.update(cx, |v, cx| {
                    v.load(cx);
                    v.mobile_configure(model, &settings, access, cx);
                    if let Some(choice) = compact_window {
                        v.mobile_set_compact_window(choice, cx);
                    }
                    let Some(profile) = account else {
                        return Ok(());
                    };
                    // The model pick can be refused (a handoff, a store error) and
                    // leave the chat on its old provider: never give it an account of
                    // the provider it did not move to.
                    if Kind::from_id(&v.summary.provider) != kind {
                        return Err(
                            "The provider did not change, so the account was not changed".into(),
                        );
                    }
                    v.mobile_switch_account(profile, cx)
                })?;
                self.update_usage_provider(cx);
                if compact_window.is_some() {
                    self.publish_mobile_catalog(cx);
                }
                if let (Some(AccessMode::FullAccess), Target::Mono(mono)) = (access, target) {
                    self.announce_mono_full_access(device, mono, cx);
                }
                Ok(reply)
            }
            ("session.rename", Target::Session(id)) => {
                let title = params["title"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                if title.is_empty() || title.chars().count() > 200 {
                    return Err("Enter a title under 200 characters".into());
                }
                let id = *id;
                if let Some(summary) = self.session_summaries.get_mut(&id) {
                    summary.title = title.clone();
                }
                if let Some(view) = self.sessions.get(&id) {
                    view.update(cx, |v, cx| v.rename(title.clone(), cx));
                }
                self.store_write("rename the session", cx, move |s| s.title(id, &title));
                self.invalidate_chrome(cx);
                cx.notify();
                Ok(reply)
            }
            ("session.archive", Target::Session(id)) => {
                if !self.session_metadata(*id, cx).summary.archived
                    && cloud::before_archive(self, device, *id, params, window, cx)?
                        == cloud::Archive::Local
                {
                    self.toggle_archive_now(*id, cx);
                }
                Ok(reply)
            }
            ("session.delete", Target::Session(id)) => {
                cloud::before_delete(self, device, *id, cx)?;
                self.delete_session(*id, window, cx);
                Ok(reply)
            }
            ("session.answerQuestion" | "session.keepQuestionOpen", target) => {
                let view = match target {
                    Target::Session(id) => self.sessions.get(id).cloned(),
                    Target::Mono(mono) => {
                        self.monos.as_ref().and_then(|m| m.read(cx).open_chat(mono))
                    }
                    Target::Chief => None,
                }
                .ok_or("This question was already answered")?;
                let request_id = params["requestId"]
                    .as_u64()
                    .ok_or("This question was already answered")?;
                // Keeping it open sends no reply, only holds a timed question.
                let answer = method == "session.answerQuestion";
                let answered = answer.then(|| &params["reply"]);
                view.update(cx, |v, cx| {
                    v.mobile_answer_question(request_id, answered, cx)
                })?;
                Ok(reply)
            }
            ("session.rename", Target::Mono(_)) => {
                Err("A Mono's conversation can't be renamed".into())
            }
            ("session.archive" | "session.delete", Target::Mono(_)) => {
                Err("This session can't be changed from the phone".into())
            }
            _ => Err("Unsupported mobile command".into()),
        }
    }

    fn mobile_send(
        &mut self,
        request: Request,
        finish: impl FnOnce(&mut Shell, Request, Result<Value, Failure>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let (device, params) = (request.device.clone(), request.params.clone());
        self.mobile_send_for(
            device,
            request.command_id.clone(),
            params,
            move |this, result| finish(this, request, result),
            cx,
        );
    }

    /// `conversation.send` for `device` under `command`: `finish` gets the reply.
    pub(super) fn mobile_send_for(
        &mut self,
        device: DeviceContext,
        command: String,
        params: Value,
        finish: impl FnOnce(&mut Shell, Result<Value, Failure>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let conversation = string(&params, "conversationId").unwrap_or_default();
        let staged = (|| {
            let target = self.mobile_target(&conversation, &device, cx)?;
            // After the conversation is resolved, so a device cannot wake or
            // start anything for one it may not reach.
            let session = match &target {
                Target::Session(id) => Some(*id),
                Target::Mono(_) | Target::Chief => None,
            };
            let plan = cloud::before_send(self, &device, session, &params, cx)?;
            let text = message_text(&params)?;
            Ok::<_, Failure>((target, text, plan))
        })();
        let (target, text, plan) = match staged {
            Ok(staged) => staged,
            Err(error) => return finish(self, Err(error)),
        };
        let stage = self.stage_mobile_attachments(&params, cx);
        cx.spawn(async move |this, cx| {
            let attachments = stage.await;
            let _ = this.update(cx, |this, cx| {
                let result =
                    attachments
                        .map_err(Failure::from)
                        .and_then(|attachments| match &target {
                            Target::Session(id) => {
                                let view = this
                                    .ensure_session(*id, cx)
                                    .ok_or("Session is no longer available")?;
                                if plan.wake {
                                    // Only now: the text is valid, the files are staged and the
                                    // submit is queued right below; a failure holds nothing.
                                    cloud::start_wake_send(this, &device, &command, *id, cx)?;
                                    view.update(cx, |v, cx| {
                                        v.mobile_wake_submit(text, attachments, cx)
                                    });
                                } else {
                                    // The link may have dropped while the files were staged.
                                    cloud::before_send_again(this, *id, cx)?;
                                    view.update(cx, |v, cx| v.mobile_submit(text, attachments, cx));
                                }
                                this.mobile_forget_unsent(*id, &device.id);
                                this.mobile.started.insert(*id);
                                Ok(())
                            }
                            Target::Chief => {
                                // The Chief answers text only; it has no files to read.
                                if !attachments.is_empty() {
                                    return Err(Failure::from("The Chief takes text only"));
                                }
                                this.monos
                                    .clone()
                                    .ok_or("The Chief is turned off")?
                                    .update(cx, |m, cx| m.chief_send(text, cx))
                                    .map_err(Failure::from)
                            }
                            Target::Mono(mono) => this
                                .monos
                                .clone()
                                .ok_or("Mono is no longer available")?
                                .update(cx, |m, cx| {
                                    m.mobile_send(
                                        mono,
                                        text,
                                        attachments
                                            .iter()
                                            .map(|p| p.to_string_lossy().into_owned())
                                            .collect(),
                                        cx,
                                    )
                                })
                                .map_err(Failure::from),
                        });
                let result = result.map(|()| {
                    if plan.wake {
                        json!({"sessionId": conversation, "wake": true, "queued": true})
                    } else {
                        json!({"sessionId": conversation})
                    }
                });
                this.schedule_mobile_push(cx);
                finish(this, result);
            });
        })
        .detach();
    }

    /// A new session from the phone, set up as a new desktop tab would be and
    /// to the phone's model sheet choice, then sent its first message.
    fn mobile_start(
        &mut self,
        request: Request,
        finish: impl FnOnce(&mut Shell, Request, Result<Value, Failure>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let params = request.params.clone();
        let prepared = (|| {
            let text = message_text(&params)?;
            let cwd = self.mobile_project_path(
                &string(&params, "projectId").unwrap_or_default(),
                &request.device,
                cx,
            )?;
            let requested = remote_access(&params)?;
            // After the project is resolved, so a device cannot start
            // anything in one it may not reach.
            if let Some(plan) = cloud::start_target(self, &request.device, &cwd, &params, cx)? {
                return Ok::<_, Failure>(Err((text, cwd, requested, plan)));
            }
            let (default_kind, default_model, default_access) = self.mobile_defaults(&cwd, cx);
            let chosen = string(&params, "harness").as_deref().and_then(Kind::parse);
            let kind = chosen.unwrap_or(default_kind);
            let model = start_model(
                &self.workspace.preferences,
                &cwd,
                chosen,
                string(&params, "model"),
                default_model,
            );
            let access = requested.unwrap_or(default_access);
            let account = self.mobile_account(kind, &cwd, &params, cx)?;
            Ok::<_, Failure>(Ok((text, cwd, kind, model, access, account)))
        })();
        let (text, cwd, kind, model, access, account) = match prepared {
            Ok(Ok(prepared)) => prepared,
            // A cloud start: the shell records the session and the instance
            // comes up in the background (H-11).
            Ok(Err((text, cwd, access, plan))) => {
                let start = cloud_start::CloudStartRequest {
                    device: request.device.clone(),
                    command_id: request.command_id.clone(),
                    text,
                    cwd,
                    access,
                    params,
                    plan,
                };
                return self.mobile_start_cloud(
                    start,
                    move |this, result| finish(this, request, result),
                    cx,
                );
            }
            Err(error) => return finish(self, request, Err(error)),
        };
        let effort = crate::conversation::preferred_effort(kind.id(), cx);
        let mut chosen_settings = model_settings(&params);
        let stage = self.stage_mobile_attachments(&params, cx);
        let store = self.store.clone();
        let work = cx.background_executor().spawn(async move {
            let attachments = stage.await?;
            let root = PathBuf::from(&cwd);
            let worktree = match params["worktreePath"].as_str() {
                Some(path) => Some(
                    project::resolve_root(&root, Some(path))?
                        .to_string_lossy()
                        .into_owned(),
                ),
                None => None,
            };
            let store = locked(&store)?;
            // Always a chat: the app drives this session, whatever the surface preference.
            let summary = store.create(kind.id(), &cwd)?;
            let mut settings = session_loading::new_session_settings(
                store
                    .desktop_preferences()
                    .and_then(|preferences| preferences.session_defaults(kind.id(), &cwd)),
                model,
            );
            settings.access = access;
            settings.account = account;
            if let Some(effort) = chosen_settings.remove("effort").or(effort) {
                settings.effort = Some(effort);
            }
            if let Some(fast) = chosen_settings.remove("fast") {
                settings.fast = fast == "true";
            }
            if let Some(thinking) = chosen_settings.remove("thinking") {
                settings.thinking = Some(thinking == "true");
            }
            settings.model_settings.extend(chosen_settings);
            settings.worktree_cwd = worktree;
            // A new worktree off HEAD is made on the first send, as workflows do.
            settings.new_worktree = params["workspaceMode"] == "worktree";
            store.save_agent_settings(summary.id, &settings)?;
            Ok::<_, Failure>((summary, settings, attachments))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let result = result.map(|(summary, settings, attachments)| {
                    let id = summary.id;
                    this.mobile.started.insert(id);
                    this.add(summary, cx);
                    if let Some(view) = this.sessions.get(&id) {
                        view.update(cx, |v, cx| {
                            v.install_transfer(settings, None, cx);
                            v.mobile_submit(text, attachments, cx);
                        });
                    }
                    this.order.retain(|s| *s != id);
                    this.order.insert(0, id);
                    this.invalidate_chrome(cx);
                    this.persist(cx);
                    cx.notify();
                    json!({"sessionId": this.mobile_session_id(id)})
                });
                this.publish_mobile_catalog(cx);
                finish(this, request, result);
            });
        })
        .detach();
    }

    /// `sessions.handoff`: the desktop's "New session with summary" for a session this device may control. The new
    /// chat runs on the same provider and model and carries the brief of everything said so far; it starts nothing
    /// and takes no focus from the desktop. The reply names it, so the web can open it.
    fn mobile_handoff(
        &mut self,
        request: Request,
        finish: impl FnOnce(&mut Shell, Request, Result<Value, Failure>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let staged = (|| {
            let conversation = string(&request.params, "conversationId").unwrap_or_default();
            let id = match self.mobile_target(&conversation, &request.device, cx)? {
                Target::Session(id) => id,
                Target::Mono(_) | Target::Chief => {
                    return Err(Failure::coded(
                        policy::Code::UnsupportedTarget.as_str(),
                        zptah_conversation::conversation::MONO_HANDOFF_REFUSAL,
                    ));
                }
            };
            // A cloud session's new chat would have to start on its instance: not from a device yet.
            if self.is_cloud(id) {
                return Err(policy::Code::UnsupportedTarget.failure());
            }
            let view = self
                .ensure_session(id, cx)
                .ok_or("This conversation is still opening on desktop; try again")?;
            view.update(cx, |v, cx| v.load(cx));
            Ok::<_, Failure>(view.read(cx).mobile_handoff(cx)?)
        })();
        let transfer = match staged {
            Ok(transfer) => transfer,
            Err(error) => return finish(self, request, Err(error)),
        };
        let work = self.transfer_work(transfer, cx);
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let result = result
                    .map(|(summary, settings, _)| {
                        let id = summary.id;
                        this.add(summary, cx);
                        if let Some(view) = this.sessions.get(&id) {
                            view.update(cx, |v, cx| v.install_transfer(settings, None, cx));
                        }
                        this.order.retain(|s| *s != id);
                        this.order.insert(0, id);
                        this.invalidate_chrome(cx);
                        this.persist(cx);
                        cx.notify();
                        json!({"sessionId": this.mobile_session_id(id)})
                    })
                    .map_err(Failure::from);
                this.publish_mobile_catalog(cx);
                finish(this, request, result);
            });
        })
        .detach();
    }

    // MARK: notifications

    /// Sends a session's notice to paired phones: always a Mono's, and
    /// another's while a phone started its current turn, which its finish
    /// ends. Not while the desktop shows that session in front of the user.
    pub(super) fn notify_mobile(
        &mut self,
        summary: &Session,
        category: &str,
        body: &str,
        cx: &mut Context<Self>,
    ) {
        let id = summary.id;
        let from_phone = if category == "agentFinished" {
            self.mobile.started.remove(&id)
        } else {
            self.mobile.started.contains(&id)
        };
        // A Mono's own chat, or one of its habit runs.
        let mono = self.monos.as_ref().and_then(|monos| {
            let mono = monos.read(cx).notification_mono(id)?;
            Some((mono.id.clone(), mono.label(), mono.session_id != Some(id)))
        });
        let is_mono = mono.is_some();
        let watching = self.window_active && self.notice_session_visible(id, cx);
        if let Some(reason) = mobile_notice_suppressed(mono.is_some(), from_phone, watching) {
            notify::log_suppressed(category, reason);
            return;
        }
        // The web preview strips markdown itself, so it gets the text before it is clipped to one paragraph.
        let raw = body;
        let body = delivery::clip_body(body);
        let web_mono = mono
            .as_ref()
            .map(|(id, name, _)| (id.clone(), name.clone()));
        let notice = match mono {
            Some((mono, name, habit)) => notify::Notice {
                title: name,
                subtitle: None,
                body: if body.is_empty() {
                    "Sent you a message".into()
                } else {
                    body
                },
                // A habit run's question is in its own session, not the
                // Mono's chat: the phone opens it as it does a Mono's
                // sessions, in any project.
                data: if habit && self.session_summaries.contains_key(&id) {
                    let mut data = self.mobile_notice_session(summary, cx);
                    data["monoId"] = json!(mono);
                    data
                } else {
                    json!({"monoId": mono})
                },
            },
            None => {
                let (project, _) = self.mobile_notice_project(summary, cx);
                notify::Notice {
                    title: monocode_core::session_title::display_title(
                        &summary.title,
                        &summary.provider,
                    )
                    .to_owned(),
                    subtitle: Some(project),
                    body: if body.is_empty() {
                        "Finished".into()
                    } else {
                        body
                    },
                    data: self.mobile_notice_session(summary, cx),
                }
            }
        };
        // A Mono's own messages are their own category; its questions and
        // approvals are like any agent's.
        let category = if self
            .monos
            .as_ref()
            .is_some_and(|monos| monos.read(cx).notification_mono(id).is_some())
            && category != "agentInput"
        {
            "monoMessages"
        } else {
            category
        };
        // Everything the web notice needs is already in `notice` and
        // `web_mono`: no further lookups.
        let project = match &web_mono {
            Some((_, name)) => name.as_str(),
            None => notice.subtitle.as_deref().unwrap_or_default(),
        };
        notify::notify_web(&notify::WebNotice {
            category,
            session_id: notice.data["sessionId"].as_str(),
            mono_id: web_mono.as_ref().map(|(id, _)| id.as_str()),
            project,
            title: &notice.title,
            preview: Some(raw),
            control_only: false,
            whole_workspace_only: false,
        });
        // A phone is never pushed about a session only web devices see: it
        // cannot open it, and its path or instance name stays off the wire.
        if is_mono || self.mobile_phone_push_allowed(id, cx) {
            self.send_mobile_notice(category, notice, false, cx);
        }
    }

    /// Tells the paired web devices that see the whole workspace about a command the Chief
    /// delivered. The text is the same short line as the desktop banner; a narrowed device never
    /// gets it (it never sees the Chief).
    pub(super) fn notify_chief_web(
        &mut self,
        summary: &Session,
        chief_name: &str,
        body: &str,
        category: &str,
        cx: &mut Context<Self>,
    ) {
        let (project, _) = self.mobile_notice_project(summary, cx);
        let session = self.mobile_session_id(summary.id);
        notify::notify_web(&notify::WebNotice {
            category,
            session_id: Some(&session),
            mono_id: None,
            project: &project,
            title: chief_name,
            preview: Some(body),
            control_only: false,
            whole_workspace_only: true,
        });
    }

    /// Tells the paired web devices with Control access that a session waits for an answer.
    pub(super) fn notify_waiting_web(
        &mut self,
        summary: &Session,
        heading: Option<&str>,
        body: &str,
        category: &str,
        cx: &mut Context<Self>,
    ) {
        let (project, _) = self.mobile_notice_project(summary, cx);
        let session = self.mobile_session_id(summary.id);
        let title = monocode_core::session_title::display_title(&summary.title, &summary.provider);
        notify::notify_web(&notify::WebNotice {
            category,
            session_id: Some(&session),
            mono_id: None,
            project: &project,
            title: heading.unwrap_or(title),
            preview: Some(body),
            control_only: true,
            whole_workspace_only: false,
        });
    }

    /// Whether phones may be pushed about session `id`: not when only web
    /// devices see it (a cloud or remote-machine session off the rail).
    fn mobile_phone_push_allowed(&self, id: i64, cx: &App) -> bool {
        !cloud::web_only_session(self, id, &self.mobile_projects(cx))
    }

    /// The project a session's notice is filed under, by name and path.
    fn mobile_notice_project(&self, summary: &Session, cx: &App) -> (String, String) {
        let key = monocode_core::files::path_key(&summary.cwd);
        let path = self
            .mobile_projects(cx)
            .into_iter()
            .find(|path| monocode_core::files::path_key(path) == key)
            .unwrap_or_else(|| summary.cwd.clone());
        (self.appearance(&path).label(&path), path)
    }

    /// Where a tap on a session's notice opens it on the phone.
    fn mobile_notice_session(&mut self, summary: &Session, cx: &App) -> Value {
        let (_, path) = self.mobile_notice_project(summary, cx);
        json!({
            "projectId": project_id(&path),
            "sessionId": self.mobile_session_id(summary.id),
        })
    }

    /// A turn the phone started ended with no finish to tell it of, as when
    /// it was stopped: the session's next turns are the desktop's again.
    pub(super) fn mobile_turn_ended(&mut self, id: i64) {
        self.mobile.started.remove(&id);
    }

    /// A Mono's report, posted to its chat on its own.
    pub(super) fn notify_mobile_post(&mut self, session: i64, body: &str, cx: &mut Context<Self>) {
        if let Some(view) = self.notification_chat(session, cx) {
            let summary = view.read(cx).summary.clone();
            self.notify_mobile(&summary, "monoMessages", body, cx);
        }
    }

    pub(super) fn send_mobile_notice(
        &self,
        category: &str,
        notice: notify::Notice,
        control_only: bool,
        cx: &App,
    ) {
        let Some(host) = self.mobile.host.clone() else {
            return;
        };
        // Only phones whose selection covers the project and Mono the notice
        // is about get it.
        let tokens = host.push_tokens_for(
            category,
            notice.data["projectId"].as_str(),
            notice.data["monoId"].as_str(),
            control_only,
        );
        if tokens.is_empty() {
            return;
        }
        cx.background_executor()
            .spawn(async move {
                match notify::send(&tokens, &notice) {
                    Ok(gone) if !gone.is_empty() => {
                        let _ = host.forget_push_tokens(&gone);
                    }
                    Ok(_) => {}
                    Err(error) => eprintln!("Mobile notification not sent: {error}"),
                }
            })
            .detach();
    }

    /// The account a new session uses: the phone's pick, checked against the
    /// final provider, else the project's selection.
    fn mobile_account(
        &self,
        kind: Kind,
        cwd: &str,
        params: &Value,
        cx: &App,
    ) -> Result<monocode_core::accounts::Profile, String> {
        let Some(center) = crate::accounts::get(cx) else {
            return Ok(Default::default());
        };
        let center = center.read(cx);
        let Some(id) = params.get("providerAccountId").filter(|v| !v.is_null()) else {
            return Ok(center.selected(kind, cwd));
        };
        if !monocode_core::accounts::supports_profiles(kind) {
            return Err("This provider does not support account switching".into());
        }
        match id.as_str() {
            Some(id) if center.book.exists(kind, id) => Ok(center.profile(id)),
            _ => Err(
                "Account is no longer available. Choose another account in the model picker."
                    .into(),
            ),
        }
    }

    /// Files a phone sent with a message, as `{ name, mimeType, data }` in
    /// base64, written where pasted files go and checked as attachments are.
    fn stage_mobile_attachments(
        &self,
        params: &Value,
        cx: &mut Context<Self>,
    ) -> Task<Result<Vec<PathBuf>, String>> {
        let value = params["attachments"].clone();
        let store = self.store.clone();
        cx.background_executor().spawn(async move {
            if value.is_null() {
                return Ok(Vec::new());
            }
            let items = value
                .as_array()
                .filter(|items| items.len() <= MAX_ATTACHMENTS)
                .ok_or(format!("Attach up to {MAX_ATTACHMENTS} files"))?;
            if items.is_empty() {
                return Ok(Vec::new());
            }
            let root = locked(&store)?
                .data_dir()
                .map(Path::to_path_buf)
                .unwrap_or_else(std::env::temp_dir)
                .join("attachments");
            std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
            let mut paths = Vec::new();
            for item in items {
                let name = item["name"]
                    .as_str()
                    .map(str::trim)
                    .filter(|name| !name.is_empty() && name.len() <= 255)
                    .ok_or("An attachment is missing its name")?;
                let data = item["data"]
                    .as_str()
                    .ok_or_else(|| format!("{name} has no contents"))?;
                use base64::Engine;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .map_err(|_| format!("{name} could not be read"))?;
                // Only the file name survives; a phone never picks the folder.
                let safe: String = Path::new(name)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "attachment".into())
                    .chars()
                    .map(|c| {
                        if c.is_control() || c == '/' || c == '\\' {
                            '_'
                        } else {
                            c
                        }
                    })
                    .collect();
                let path = root.join(format!("mobile-{}-{safe}", monocode_core::mono::new_id()));
                std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                paths.push(path);
            }
            monocode_core::composer::validate_attachments(&paths)?;
            Ok(paths)
        })
    }

    // MARK: models and accounts

    /// What the phone's model sheet offers: each provider the desktop picker
    /// shows, their models and settings, the permission modes, the accounts,
    /// and what the conversation or a new session in the project runs with.
    fn mobile_models(&mut self, request: Request, cx: &mut Context<Self>) {
        let params = request.params.clone();
        let current = match string(&params, "conversationId") {
            Some(conversation) => self
                .mobile_target(&conversation, &request.device, cx)
                .and_then(|target| {
                    let view = match &target {
                        Target::Session(id) => self.sessions.get(id).cloned(),
                        Target::Mono(mono) => {
                            self.monos.as_ref().and_then(|m| m.read(cx).open_chat(mono))
                        }
                        Target::Chief => self
                            .monos
                            .as_ref()
                            .and_then(|m| m.read(cx).chief_chat().cloned()),
                    };
                    match view {
                        Some(view) => {
                            let v = view.read(cx);
                            Ok((
                                v.summary.cwd.clone(),
                                Kind::from_id(&v.summary.provider),
                                v.mobile_model().map(str::to_owned),
                                v.mobile_model_settings(),
                                v.settings.access,
                                Some(v.settings.account.id.clone()),
                            ))
                        }
                        None => match target {
                            Target::Session(id) => {
                                let summary = self
                                    .session_summaries
                                    .get(&id)
                                    .ok_or("Session is no longer available")?;
                                let settings =
                                    locked(&self.store)?.agent_settings(id)?.unwrap_or_default();
                                Ok((
                                    summary.cwd.clone(),
                                    Kind::from_id(&summary.provider),
                                    settings.model.clone(),
                                    mobile_settings_of(&settings),
                                    settings.access,
                                    Some(settings.account.id.clone()),
                                ))
                            }
                            Target::Chief => Err(Failure::from(
                                "This conversation is still opening on desktop; try again",
                            )),
                            // Not open here: what its saved conversation runs with.
                            Target::Mono(mono) => {
                                let id = self
                                    .monos
                                    .as_ref()
                                    .and_then(|m| m.read(cx).roster.get(&mono)?.session_id)
                                    .ok_or(
                                        "This conversation is still opening on desktop; try again",
                                    )?;
                                let store = locked(&self.store)?;
                                let (cwd, provider) = match self.session_summaries.get(&id) {
                                    Some(summary) => {
                                        (summary.cwd.clone(), summary.provider.clone())
                                    }
                                    None => store
                                        .sessions()?
                                        .into_iter()
                                        .find(|s| s.id == id)
                                        .map(|s| (s.cwd, s.provider))
                                        .ok_or("Session is no longer available")?,
                                };
                                let settings = store.agent_settings(id)?.unwrap_or_default();
                                Ok((
                                    cwd,
                                    Kind::from_id(&provider),
                                    settings.model.clone(),
                                    mobile_settings_of(&settings),
                                    settings.access,
                                    Some(settings.account.id.clone()),
                                ))
                            }
                        },
                    }
                }),
            // The protocol makes both scopes optional: the web's transcript model names, the
            // default-model settings and the Mono editor ask without one. Unscoped, the catalog
            // is the desktop-wide one (no project's own preferences), not a refusal.
            None => match string(&params, "projectId").filter(|id| !id.is_empty()) {
                Some(id) => self.mobile_project_path(&id, &request.device, cx),
                None => Ok(String::new()),
            }
            .map(|cwd| {
                let (kind, model, access) = self.mobile_defaults(&cwd, cx);
                let mut settings = HashMap::new();
                if let Some(effort) = crate::conversation::preferred_effort(kind.id(), cx) {
                    settings.insert("effort".into(), effort);
                }
                (cwd, kind, model, settings, access, None)
            }),
        };
        let (cwd, kind, model, settings, access, account) = match current {
            Ok(current) => current,
            Err(error) => return request.reply(Err(error)),
        };
        let hidden = hidden_providers(&self.workspace.preferences, &cwd);
        let center = crate::accounts::get(cx).map(|c| c.read(cx));
        let account_kinds = [Kind::Claude, Kind::Codex];
        let accounts: Vec<Value> = center
            .map(|center| {
                account_kinds
                    .iter()
                    .flat_map(|kind| center.book.list(*kind))
                    .map(|a| {
                        let mut value =
                            json!({"id": a.id, "provider": a.provider, "label": a.label});
                        if a.id == monocode_core::accounts::DEFAULT {
                            value["isDefault"] = json!(true);
                        }
                        value
                    })
                    .collect()
            })
            .unwrap_or_default();
        let selected: serde_json::Map<String, Value> = account_kinds
            .iter()
            .map(|k| {
                (
                    k.id().to_owned(),
                    json!(
                        center
                            .map(|c| c.book.selected(*k, &cwd))
                            .unwrap_or_default()
                    ),
                )
            })
            .collect();
        let profiles: Vec<(Kind, monocode_core::accounts::Profile)> = Kind::ALL
            .into_iter()
            .map(|k| {
                let profile = center.map(|c| c.selected(k, &cwd)).unwrap_or_default();
                (k, profile)
            })
            .collect();
        let account = account.filter(|_| monocode_core::accounts::supports_profiles(kind));
        let work = cx.background_executor().spawn(async move {
            let harnesses: Vec<Kind> = profiles
                .iter()
                .map(|(k, _)| *k)
                .filter(|k| !hidden.iter().any(|h| h == k.id()))
                .filter(|k| monocode_core::provider::resolve(*k).is_some())
                .collect();
            let mut current_model = mobile_catalog::model_id(kind, model.as_deref());
            let models: Vec<Value> = profiles
                .iter()
                .filter(|(k, _)| harnesses.contains(k))
                .flat_map(|(k, profile)| {
                    let rows = monocode_core::catalog::models_for(*k, profile).unwrap_or_default();
                    if *k == kind {
                        current_model = mobile_catalog::current_model_id(kind, model.as_deref(), &rows);
                    }
                    rows
                        .into_iter()
                        .map(move |m| catalog_model(*k, m))
                })
                .collect();
            let mut current = json!({
                "harness": kind.id(),
                "model": current_model,
                "modelSettings": settings,
                "runtimeMode": access.id(),
            });
            if let Some(account) = account {
                current["providerAccountId"] = json!(account);
            }
            json!({
                "harnesses": harnesses.iter().map(|k| json!({"id": k.id(), "label": k.label()})).collect::<Vec<_>>(),
                "models": models,
                "runtimeModes": remote_runtime_modes(),
                "accounts": accounts,
                "selectedAccounts": selected,
                "current": current,
            })
        });
        cx.spawn(async move |_, _| request.reply(Ok(work.await)))
            .detach();
    }

    /// `visual.dispatch`: a control of an inline visual was used on a web device. The event runs in that device's own
    /// runtime of the visual (never the one on screen here) and the answer is the tree that follows. Class Read: it
    /// reaches no file, network or shell and changes nothing here or on another device.
    fn mobile_visual_dispatch(&mut self, request: Request, cx: &mut Context<Self>) {
        use crate::mobile::visual_remote::{Key, MAX_VALUE_BYTES};
        let ask = match VisualDispatch::read(&request.params) {
            Ok(ask) => ask,
            Err(error) => return request.reply(Err(error.into())),
        };
        let target = match self.mobile_target(&ask.conversation_id, &request.device, cx) {
            Ok(target) => target,
            Err(error) => return request.reply(Err(error)),
        };
        if ask.value.to_string().len() > MAX_VALUE_BYTES {
            return request.reply(Err("Visual event payload is too large".into()));
        }
        // After the shape and the selection, before any work: a device that taps faster than it can read, or whose
        // taps have used up its share of the foreground thread, waits.
        if !self.mobile.visuals.allow(&request.device.id) {
            return request.reply(Err(policy::Code::Busy.failure()));
        }
        let key = Key {
            device: request.device.id.clone(),
            conversation: ask.conversation_id.clone(),
            turn: ask.turn_id.clone().unwrap_or_default(),
            item: ask.item_id.clone(),
        };
        let item = ask.item_id.clone();
        // The document of the row, with its id: the row index can move, the id says it is still the visual asked for.
        let find = |rows: &[Row], item: &str| {
            turns::visual_document_at(rows, item).map(|d| (d.id, d.source))
        };
        let page = ask.turn_id.as_deref().and_then(page_turn);
        // The open chat's rows are in memory and may change: always read them (a page turn is never among them).
        if page.is_none()
            && let Some(found) =
                self.with_live_snapshot(&target, &request.device, cx, |s| find(s.rows, &item))
        {
            return self.finish_visual_dispatch(request, key, ask, Ok(found));
        }
        // A conversation that is not open does not change: a runtime kept for this document answers with its own
        // source and the session is not read again for every tap.
        if let Some(cached) = self.mobile.visuals.cached_source(&key, &ask.document_id) {
            return self.finish_visual_dispatch(request, key, ask, Ok(Some(cached)));
        }
        // A turn of an older page is read from the store at its page's cursor; the rest from the saved rows.
        if let Some((cursor, _)) = page {
            let session = match &target {
                Target::Session(id) => Some(*id),
                Target::Mono(mono) => self
                    .monos
                    .as_ref()
                    .and_then(|m| m.read(cx).roster.get(mono)?.session_id),
                Target::Chief => None,
            };
            let Some(session) = session else {
                return request.reply(Err(visual_gone()));
            };
            let store = self.store.clone();
            let work = cx.background_executor().spawn(async move {
                let page = locked(&store)?.load_before(session, cursor, false)?;
                Ok::<_, String>(
                    turns::visual_document_at(&page.rows, &item).map(|d| (d.id, d.source)),
                )
            });
            cx.spawn(async move |this, cx| {
                let found = work.await;
                let _ = this.update(cx, |this, _| {
                    this.finish_visual_dispatch(request, key, ask, found)
                });
            })
            .detach();
            return;
        }
        let load = self.load_saved(&target, &request.device, cx);
        cx.spawn(async move |this, cx| {
            let found = load.await.map(|saved| find(&saved.rows, &item));
            let _ = this.update(cx, |this, _| {
                this.finish_visual_dispatch(request, key, ask, found)
            });
        })
        .detach();
    }

    fn finish_visual_dispatch(
        &mut self,
        request: Request,
        key: crate::mobile::visual_remote::Key,
        ask: VisualDispatch,
        found: Result<Option<(String, String)>, String>,
    ) {
        use crate::mobile::visual_remote::Outcome;
        let (document, source) = match found {
            // The row is not the visual the device asked for (the rows moved): never another visual's tree.
            Ok(Some((document, source))) if document == ask.document_id => (document, source),
            Ok(_) => return request.reply(Err(visual_gone())),
            Err(error) => return request.reply(Err(error.into())),
        };
        match self
            .mobile
            .visuals
            .dispatch(key, &document, &source, &ask.handler, ask.value)
        {
            Outcome::Tree { tree, reset } => {
                request.reply(Ok(json!({"tree": tree, "reset": reset})))
            }
            Outcome::Failed(error) => request.reply(Err(error.into())),
        }
    }

    /// A document a Mono wrote, for the phone's reader: only one a Mono's
    /// chat lists, read from the store when the roster has no body for it.
    fn mobile_document(&mut self, request: Request, cx: &mut Context<Self>) {
        let id = string(&request.params, "documentId").unwrap_or_default();
        let listed = self.monos.as_ref().and_then(|monos| {
            monos.read(cx).roster.monos.iter().find_map(|mono| {
                if !in_selection(&request.device.monos, &mono.id) {
                    return None;
                }
                let document = mono.documents.iter().find(|d| d.id == id);
                (document.is_some() || mono.desktop_document_ids.contains(&id))
                    .then(|| document.cloned())
            })
        });
        let Some(document) = listed else {
            return request.reply(Err("This document is no longer available".into()));
        };
        // A visual runs here and goes as its rendered tree, which the phone
        // draws with the same dither; its source stays on the desktop.
        let reply = |document: monocode_core::mono::Document| {
            let mut value =
                json!({"title": document.title, "kind": document.kind, "body": document.body});
            if document.kind == "visual" {
                match visual_tree(&document.body) {
                    Ok(tree) => value["tree"] = tree,
                    Err(error) => value["treeError"] = json!(error),
                }
            }
            value
        };
        if let Some(document) = document.filter(|d| !d.body.is_empty()) {
            return request.reply(Ok(reply(document)));
        }
        let store = self.store.clone();
        let work = cx
            .background_executor()
            .spawn(async move { locked(&store)?.mono_document(&id) });
        cx.spawn(async move |_, _| {
            request.reply(
                work.await
                    .and_then(|document| {
                        document
                            .map(reply)
                            .ok_or_else(|| "This document is no longer available".into())
                    })
                    .map_err(Failure::from),
            )
        })
        .detach();
    }

    /// A Mono's details for the phone's profile, or a change to its look.
    fn mobile_mono(&mut self, request: Request, cx: &mut Context<Self>) {
        let id = string(&request.params, "monoId").unwrap_or_default();
        if request.method != "mono.create" && !in_selection(&request.device.monos, &id) {
            return request.reply(Err(not_selected()));
        }
        if matches!(request.method.as_str(), "mono.create" | "mono.update")
            && let Err(error) = check_mono_fields(&request.method, &request.params)
        {
            return request.reply(Err(error));
        }
        let Some(monos) = self.monos.clone() else {
            return request.reply(Err("Mono is no longer available".into()));
        };
        let result = if request.method == "mono.create" {
            let result = monos.update(cx, |monos, cx| monos.mobile_create(cx));
            if let Ok(created) = &result {
                // The creator must be able to open and edit what it made, even
                // when its selection lists only some Monos. The Mono exists and
                // is saved by now: a failed grant is logged, never returned as
                // an error (the user would press Create again and make a second
                // Mono), and the catalog is published either way.
                if let (Some(host), Some(new_id)) =
                    (self.mobile.host.as_ref(), string(created, "monoId"))
                    && let Err(error) =
                        host.grant_mono(&request.device.id, request.device.kind, &new_id)
                {
                    eprintln!("Could not add the created Mono to the device's selection: {error}");
                }
                self.publish_mobile_catalog(cx);
            }
            result
        } else if request.method == "mono.delete" {
            // The device was already told it failed: nothing is deleted behind its back.
            if request.is_abandoned() {
                return;
            }
            return self.mobile_mono_delete(request, &id, cx);
        } else if request.method == "mono.update" {
            // Projects come as the phone's IDs; the roster keeps paths.
            let mut params = request.params.clone();
            if let Some(add) = string(&request.params, "addProject") {
                match self.mobile_project_path(&add, &request.device, cx) {
                    Ok(path) => params["addPath"] = json!(path),
                    Err(error) => return request.reply(Err(error)),
                }
            }
            if let Some(remove) = string(&request.params, "removeProject") {
                if !in_selection(&request.device.projects, &remove) {
                    return request.reply(Err(not_selected()));
                }
                let paths: Vec<String> = monos
                    .read(cx)
                    .roster
                    .get(&id)
                    .map(|mono| {
                        mono.projects
                            .iter()
                            .filter(|p| project_id(p) == remove)
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                params["removePaths"] = json!(paths);
            }
            let result = monos.update(cx, |monos, cx| monos.mobile_update(&id, &params, cx));
            // The phone's drawer and header show the new look at once.
            if result.is_ok() {
                self.audit_mono_settings(&request.device, &id, &request.params);
                self.publish_mobile_catalog(cx);
            }
            result
        } else {
            // Status lines and counts only from the projects this device selected.
            let mut views = self.mono_session_views(cx);
            if request.device.projects.is_some() {
                let projects = self.mobile_projects(cx);
                views.retain(|view| {
                    let key = monocode_core::files::path_key(&view.cwd);
                    let project = projects
                        .iter()
                        .find(|path| monocode_core::files::path_key(path) == key)
                        .map(|path| project_id(path))
                        .unwrap_or_else(|| project_id(&view.cwd));
                    in_selection(&request.device.projects, &project)
                });
            }
            let profile = monos.update(cx, |monos, cx| monos.mobile_profile(&id, &views, cx));
            let files = monos.update(cx, |monos, cx| monos.mobile_reset_files(&id, cx));
            // The conversation's provider files are read off the main thread.
            cx.spawn(async move |_, _| {
                let result = match (profile, files.await) {
                    (Ok(mut profile), Some(files)) => {
                        profile["resetFiles"] = files;
                        Ok(profile)
                    }
                    (profile, _) => profile,
                };
                request.reply(result.map_err(Failure::from));
            })
            .detach();
            return;
        };
        request.reply(result.map_err(Failure::from));
    }

    /// `mono.delete`, answered once the list without the Mono is on disk. A finished delete is
    /// recorded and announced before it is answered, so it is on record however the call itself
    /// ends; one that could not be saved is neither, and the device is told so.
    fn mobile_mono_delete(&mut self, request: Request, id: &str, cx: &mut Context<Self>) {
        let (device, name, deleted) = match self.start_mono_delete(&request, id, cx) {
            Ok(started) => started,
            Err(error) => return request.reply(Err(error)),
        };
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let result = deleted.await;
            if result.is_ok() {
                audit::record_lifecycle(
                    audit::Lifecycle::MonoDeleted,
                    &device.id,
                    &device.fingerprint,
                    audit::Transport::Web,
                    Some(&format!("mono={id}")),
                );
            }
            let _ = this.update(cx, |shell, cx| {
                if result.is_ok() {
                    // The person at this computer is always told that a device deleted a Mono.
                    let who = match device.name.trim() {
                        "" => "A remote device",
                        name => name,
                    };
                    shell.remote_notice(
                        "monocode-remote-delete",
                        "Remote delete",
                        &format!("{who} deleted {}.", name.as_deref().unwrap_or("a Mono")),
                        cx,
                    );
                }
                // Also after a failure: the Mono is in the list again.
                shell.publish_mobile_catalog(cx);
                shell.push_mobile_watches(cx);
            });
            request.reply(result.map_err(Failure::from));
        })
        .detach();
    }

    /// Decides a `mono.delete` again, with nothing awaited between the decision and the delete, and
    /// starts it: the device as it is now, the Mono's name, and the outcome of the write.
    #[allow(clippy::type_complexity)]
    fn start_mono_delete(
        &mut self,
        request: &Request,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<
        (
            monocode_core::mobile::host::Device,
            Option<String>,
            Task<Result<Value, String>>,
        ),
        Failure,
    > {
        // Only the host sets this, once the server accepted a passkey ticket for this delete.
        if request.params[policy::TICKET_VERIFIED] != true {
            return Err(policy::Code::FreshRequired.failure());
        }
        let (Some(monos), Some(host)) = (self.monos.clone(), self.mobile.host.clone()) else {
            return Err("Mono is no longer available".into());
        };
        // The device may have been revoked, lowered or narrowed while the call waited here.
        let device = host.authorize_again(&request.device, &request.method, &request.params)?;
        // Read before the delete: the notice names the Mono as it was.
        let name = monos.read(cx).mono_label(id);
        let deleted = monos.update(cx, |monos, cx| monos.mobile_delete(id, cx));
        Ok((device, name, deleted))
    }

    /// Writes what a device set of a Mono's heartbeat or peer-message switch to the audit log
    /// (the generic line names only the method). The detail is the setting and its value, never
    /// content.
    fn audit_mono_settings(&self, device: &DeviceContext, mono: &str, params: &Value) {
        let mut detail = format!("mono={mono}");
        let mut changed = false;
        if let Some(minutes) = params["heartbeatMinutes"].as_u64() {
            detail.push_str(&format!(" heartbeatMinutes={minutes}"));
            changed = true;
        }
        if let Some(on) = params["acceptPeerMessages"].as_bool() {
            detail.push_str(&format!(" acceptPeerMessages={on}"));
            changed = true;
        }
        if changed {
            audit::record_lifecycle(
                audit::Lifecycle::MonoSettingChange,
                &device.id,
                &self.mobile_fingerprint(&device.id),
                match device.kind {
                    DeviceKind::Phone => audit::Transport::Quic,
                    DeviceKind::Web => audit::Transport::Web,
                    DeviceKind::Peer => audit::Transport::Peer,
                },
                Some(&detail),
            );
        }
    }

    /// The phone's Reset conversation. It answers once the reset is over, as a
    /// command, so a repeat of it under the same ID never resets again.
    fn mobile_mono_reset(
        &mut self,
        request: Request,
        finish: impl FnOnce(&mut Shell, Request, Result<Value, Failure>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let id = string(&request.params, "monoId").unwrap_or_default();
        if !in_selection(&request.device.monos, &id) {
            return finish(self, request, Err(not_selected()));
        }
        let Some(monos) = self.monos.clone() else {
            return finish(self, request, Err("Mono is no longer available".into()));
        };
        // A missing or non-boolean `deleteFiles` is the default (delete exactly
        // when the provider supports it); only `false` keeps the files.
        let delete_files = request.params["deleteFiles"].as_bool();
        // Read before the reset: the notice names the Mono as it was.
        let mono_name = monos.read(cx).mono_label(&id);
        let by_web = request.device.kind == DeviceKind::Web;
        let device_name = by_web.then(|| self.mobile_device_name(&request.device.id));
        let work = monos.update(cx, |monos, cx| monos.mobile_reset(&id, delete_files, cx));
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if result.is_ok() {
                    // The person at this computer is always told that a web
                    // device reset a conversation. A phone raises no banner.
                    if let Some(device) = &device_name {
                        let name = mono_name.as_deref().unwrap_or("a Mono");
                        this.remote_notice(
                            "monocode-remote-reset",
                            "Remote reset",
                            &format!("{device} reset {name}'s conversation."),
                            cx,
                        );
                    }
                    // What the watches kept belongs to the deleted conversation;
                    // they follow the fresh chat once it opens (`ChatOpened`).
                    this.reset_mobile_watches(&id);
                    this.publish_mobile_catalog(cx);
                    this.push_mobile_watches(cx);
                }
                finish(this, request, result.map_err(Failure::from));
            });
        })
        .detach();
    }

    /// `mono.emoji`: one emoji picture of a pack this Mono selected, for the web to draw.
    fn mobile_mono_emoji(&mut self, request: Request, cx: &mut Context<Self>) {
        let id = string(&request.params, "monoId").unwrap_or_default();
        // The Chief's pictures follow the Chief's own visibility rule, not a Mono selection.
        let allowed = if id == policy::CHIEF_CONVERSATION {
            policy::chief_visible(&request.device)
        } else {
            in_selection(&request.device.monos, &id)
        };
        if !allowed {
            return request.reply(Err(not_selected()));
        }
        let hash = string(&request.params, "hash").unwrap_or_default();
        let valid =
            hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        let Some(monos) = self.monos.clone().filter(|_| valid) else {
            return request.reply(Err(policy::Code::NotFound.failure()));
        };
        let work = monos.update(cx, |monos, cx| monos.mobile_emoji_file(&id, &hash, cx));
        cx.spawn(async move |_, _| {
            request.reply(work.await.map_err(policy::Code::failure));
        })
        .detach();
    }

    /// Makes the watches of a Mono forget its conversation: they show the
    /// fresh one from its first frame instead of the deleted messages.
    fn reset_mobile_watches(&mut self, mono: &str) {
        for watch in self.mobile.watches.values_mut() {
            if matches!(&watch.target, Target::Mono(id) if id == mono) {
                watch.saved = None;
                watch.baseline = None;
                watch.from = None;
                watch.observed = None;
                watch._observers = Vec::new();
            }
        }
    }

    /// A Mono's soul or memory for the phone to read, or its edit to save.
    /// `mono.board` and `mono.boardUpdate`: a selected Mono's task board, read or changed as the
    /// user. The policy already refused `mono.boardUpdate` to a read-only device.
    fn mobile_mono_board(&mut self, request: Request, cx: &mut Context<Self>) {
        let id = string(&request.params, "monoId").unwrap_or_default();
        if !in_selection(&request.device.monos, &id) {
            return request.reply(Err(not_selected()));
        }
        let Some(monos) = self.monos.clone() else {
            return request.reply(Err("Mono is no longer available".into()));
        };
        let update = request.method == "mono.boardUpdate";
        let work = monos.update(cx, |monos, cx| {
            monos.mobile_board(&id, update, &request.params, cx)
        });
        cx.spawn(async move |_, _| request.reply(work.await.map_err(Failure::from)))
            .detach();
    }
    /// `mono.actionLog`: a selected Mono's audit trail, read only, filtered by class and outcome.
    fn mobile_mono_action_log(&mut self, request: Request, cx: &mut Context<Self>) {
        let id = string(&request.params, "monoId").unwrap_or_default();
        if !in_selection(&request.device.monos, &id) {
            return request.reply(Err(not_selected()));
        }
        let Some(monos) = self.monos.clone() else {
            return request.reply(Err("Mono is no longer available".into()));
        };
        let work = monos.update(cx, |monos, cx| {
            monos.mobile_action_log(&id, &request.params, cx)
        });
        cx.spawn(async move |_, _| request.reply(work.await.map_err(Failure::from)))
            .detach();
    }
    /// `mono.runAction`: runs one of a selected Mono's actions, as the user's message in its
    /// chat. The policy already refused it to a read-only device.
    fn mobile_mono_run_action(&mut self, request: Request, cx: &mut Context<Self>) {
        let id = string(&request.params, "monoId").unwrap_or_default();
        if !in_selection(&request.device.monos, &id) {
            return request.reply(Err(not_selected()));
        }
        let Some(monos) = self.monos.clone() else {
            return request.reply(Err("Mono is no longer available".into()));
        };
        let result = monos.update(cx, |monos, cx| {
            monos.mobile_run_action(&id, &request.params, cx)
        });
        request.reply(result.map_err(Failure::from));
    }
    fn mobile_mono_file(&mut self, request: Request, cx: &mut Context<Self>) {
        let id = string(&request.params, "monoId").unwrap_or_default();
        if !in_selection(&request.device.monos, &id) {
            return request.reply(Err(not_selected()));
        }
        // Only `mono.saveFile` writes. A `text` or `expectedHash` on a read is
        // a save in disguise: refused for web and read devices, and audited by
        // the core as the save it is (security finding C1).
        let writes = !request.params["text"].is_null() || !request.params["expectedHash"].is_null();
        if writes && request.method == "mono.file" {
            if request.device.kind == policy::DeviceKind::Web {
                return request.reply(Err(policy::Code::Forbidden.failure()));
            }
            if request.device.permission != policy::Permission::Control {
                return request.reply(Err(policy::Code::ReadOnly.failure()));
            }
        }
        let Some(monos) = self.monos.clone() else {
            return request.reply(Err("Mono is no longer available".into()));
        };
        let work = monos.update(cx, |monos, cx| monos.mobile_file(&id, &request.params, cx));
        cx.spawn(async move |_, _| request.reply(work.await.map_err(Failure::from)))
            .detach();
    }

    /// `host.health`: CPU, memory, load and the heavy processes the sessions started, for a web
    /// device's status chip. A reading is taken at most every `MIN_INTERVAL` however many devices
    /// ask, off the UI thread; everyone else is served the last one. Read only, and a device sees
    /// only the sessions of its own selection.
    fn mobile_host_health(&mut self, request: Request, cx: &mut Context<Self>) {
        use monocode_core::host_health::{self, Due};
        let now = std::time::Instant::now();
        let due = self.mobile.health.tracker.due(now);
        if self.mobile.health.measuring {
            self.mobile.health.waiting.push(request);
            return;
        }
        if due == Due::No
            && let Some(health) = self.mobile.health.last.clone()
        {
            return self.reply_host_health(request, &health, cx);
        }
        self.mobile.health.measuring = true;
        self.mobile.health.waiting.push(request);
        let fresh = due == Due::Fresh;
        cx.spawn(async move |this, cx| {
            if fresh {
                host_health::forget_cpu();
            }
            let measurement = cx
                .background_executor()
                .spawn(async { host_health::measure() })
                .await;
            let _ = this.update(cx, |shell, cx| {
                let health = shell.mobile.health.tracker.observe(
                    measurement,
                    std::time::Instant::now(),
                    fresh,
                );
                shell.mobile.health.measuring = false;
                shell.mobile.health.last = Some(health.clone());
                for request in std::mem::take(&mut shell.mobile.health.waiting) {
                    shell.reply_host_health(request, &health, cx);
                }
            });
        })
        .detach();
    }

    fn reply_host_health(
        &mut self,
        request: Request,
        health: &monocode_core::host_health::Health,
        cx: &mut Context<Self>,
    ) {
        let value = self.host_health_value(health, &request.device, cx);
        request.reply(Ok(value));
    }

    /// The reading as this device may see it: a process of a session the device could not open
    /// through `mobile_target` (project or Mono selection, web-only for a phone) is left out, so
    /// the two rules cannot drift apart.
    fn host_health_value(
        &mut self,
        health: &monocode_core::host_health::Health,
        device: &DeviceContext,
        cx: &App,
    ) -> Value {
        health.to_value(|session| {
            let wire = self.mobile_session_id(session);
            matches!(
                self.mobile_target(&wire, device, cx),
                Ok(Target::Session(_))
            )
            .then_some(wire)
        })
    }

    /// The desktop footer's usage windows for a provider's accounts, from the
    /// same cache; only an explicit refresh probes again, as the desktop's refresh button does
    /// (for a setup token that spends a little quota, at most once a minute per account). An
    /// account still being checked when the wait ends answers its last reading with `stale: true`.
    fn mobile_usage(&mut self, request: Request, cx: &mut Context<Self>) {
        let kind = match request.params["provider"].as_str() {
            Some("claude") => Kind::Claude,
            Some("codex") => Kind::Codex,
            _ => {
                return request.reply(Err(
                    "Usage is only available for Claude Code and Codex accounts".into(),
                ));
            }
        };
        let Some(center) = crate::accounts::get(cx) else {
            return request.reply(Ok(json!({"accounts": {}})));
        };
        let refresh = request.params["refresh"] == true;
        let accounts: Vec<String> = center
            .read(cx)
            .book
            .list(kind)
            .into_iter()
            .map(|a| a.id)
            .collect();
        center.update(cx, |center, cx| {
            for id in &accounts {
                let key = crate::accounts::Key::new(kind, center.profile(id), None);
                if refresh {
                    center.refresh_manual(key, cx);
                } else {
                    center.refresh(key, false, cx);
                }
            }
        });
        let wait = if refresh {
            USAGE_REFRESH_WAIT
        } else {
            USAGE_WAIT
        };
        let show_remaining = self.workspace.preferences.show_remaining_usage;
        cx.spawn(async move |_, cx| {
            // Wait briefly for probes in flight, as the footer would.
            for _ in 0..wait.as_millis() / USAGE_POLL.as_millis() {
                let fetching = cx
                    .update(|cx| {
                        let center = center.read(cx);
                        accounts.iter().any(|id| {
                            let key = crate::accounts::Key::new(kind, center.profile(id), None);
                            center.usage.get(&key).is_some_and(|state| state.fetching)
                        })
                    });
                if !fetching {
                    break;
                }
                cx.background_executor().timer(USAGE_POLL).await;
            }
            let result = cx.update(|cx| {
                let center = center.read(cx);
                let now = monocode_core::usage::now_ms();
                let snapshots: serde_json::Map<String, Value> = accounts
                    .iter()
                    .map(|id| {
                        let key = crate::accounts::Key::new(kind, center.profile(id), None);
                        let state = center.usage.get(&key);
                        let status = center.status(kind, id);
                        let snapshot = state.and_then(|s| s.snapshot.as_ref());
                        let meters: Vec<Value> = snapshot
                            .map(|s| s.windows.as_slice())
                            .unwrap_or_default()
                            .iter()
                            .filter_map(|window| {
                                let title = match window.minutes {
                                    300 => "5h",
                                    10_080 => "Weekly",
                                    43_200 => "Monthly",
                                    _ => return None,
                                };
                                let title = match &window.group {
                                    Some(group) => format!("{title} · {group}"),
                                    None => title.to_string(),
                                };
                                let used = window.used_percent.clamp(0., 100.);
                                let percent = if show_remaining { 100. - used } else { used };
                                let reset = match window.resets_at {
                                    None => window.label(),
                                    Some(at) if at <= now => "reset due".into(),
                                    Some(at) => format!("Resets in {}", monocode_core::usage::duration(at - now)),
                                };
                                Some(json!({
                                    "title": title,
                                    "usedPercent": used,
                                    "percent": percent,
                                    "label": format!("{percent:.0}% {}", if show_remaining { "left" } else { "used" }),
                                    "reset": reset,
                                }))
                            })
                            .collect();
                        (
                            id.clone(),
                            json!({
                                "status": {
                                    "tone": tone_id(status.tone),
                                    "label": status.label,
                                    "detail": status.detail,
                                },
                                "updatedAt": snapshot.map_or(0, |s| s.updated_at),
                                "stale": state.is_none_or(|s| s.fetching || s.error.is_some()),
                                "meters": meters,
                            }),
                        )
                    })
                    .collect();
                json!({"accounts": snapshots})
            });
            request.reply(Ok(result));
        })
        .detach();
    }
}

/// Adds `fields` to a read result, leaving every field it already has.
/// The proposals routed through the Mono `mono` of this machine. A route through a Mono of
/// another desktop never matches, whatever its Mono id: a remote proposal is not in a local
/// Mono's pending map.
fn relay_proposals<'a>(
    proposals: &'a [monocode_core::mono::chief::Proposal],
    mono: &'a str,
) -> impl Iterator<Item = &'a monocode_core::mono::chief::Proposal> {
    proposals
        .iter()
        .filter(move |p| p.route.local_mono() == Some(mono))
}

fn merge_fields(mut value: Value, fields: Map<String, Value>) -> Value {
    if let Value::Object(object) = &mut value {
        for (key, field) in fields {
            object.entry(key).or_insert(field);
        }
    }
    value
}

fn tone_id(tone: Tone) -> &'static str {
    match tone {
        Tone::Ready => "ready",
        Tone::Low => "low",
        Tone::Exhausted => "exhausted",
        Tone::Checking => "checking",
        _ => "unknown",
    }
}

/// The parameters of `visual.dispatch`, read strictly: an unknown or misshapen field is refused.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct VisualDispatch {
    conversation_id: String,
    #[serde(default)]
    turn_id: Option<String>,
    item_id: String,
    /// The visual document's id, from the snapshot item: the row `item_id` names must still hold this document.
    document_id: String,
    handler: String,
    value: Value,
}

impl VisualDispatch {
    fn read(params: &Value) -> Result<Self, String> {
        let ask: Self = serde_json::from_value(params.clone())
            .map_err(|_| "Invalid visual event".to_owned())?;
        let item_ok = ask.item_id.strip_prefix('r').is_some_and(|row| {
            (1..=9).contains(&row.len()) && row.bytes().all(|b| b.is_ascii_digit())
        });
        let value_ok = match &ask.value {
            Value::Null | Value::Bool(_) => true,
            Value::String(text) => text.len() <= 4096,
            Value::Number(number) => number.as_f64().is_some_and(f64::is_finite),
            _ => false,
        };
        if ask.conversation_id.is_empty()
            || ask.conversation_id.len() > 256
            || ask
                .turn_id
                .as_ref()
                .is_some_and(|t| t.is_empty() || t.len() > 64)
            || !item_ok
            || ask.document_id.is_empty()
            || ask.document_id.len() > 96
            || ask.handler.is_empty()
            || ask.handler.len() > 64
            || !value_ok
        {
            return Err("Invalid visual event".into());
        }
        Ok(ask)
    }
}

fn visual_gone() -> Failure {
    "This visual is no longer available".into()
}

/// An older page's turn ID, `p{cursor}t{row}`: its page's store cursor and
/// the row its turn starts at.
fn page_turn(id: &str) -> Option<(i64, usize)> {
    let (cursor, row) = id.strip_prefix('p')?.split_once('t')?;
    Some((cursor.parse().ok()?, row.parse().ok()?))
}

/// See `Shell::mobile_older_page`. Before a page's first turn it reads the
/// page before that one.
fn older_page(
    store: &monocode_core::store::Store,
    session: i64,
    mut cursor: i64,
    before: Option<usize>,
    limit: usize,
    mut look: PageLook,
) -> Result<Value, Failure> {
    if look.harness.is_empty()
        && let Some(saved) = store.sessions()?.into_iter().find(|s| s.id == session)
    {
        look.harness = saved.provider;
        look.cwd = saved.cwd;
    }
    let mut page = store.load_before(session, cursor, false)?;
    let mut before = before.map(|row| format!("t{row}"));
    loop {
        // The page's turns, or None when the turn asked for is its first.
        let turns = {
            let snapshot = Snapshot {
                rows: &page.rows,
                turns: &page.turns,
                cwd: &look.cwd,
                exec_cwd: &look.cwd,
                harness: &look.harness,
                model: look.model.clone(),
                busy: false,
                waiting: None,
                mono: look.mono.clone(),
                pending: Vec::new(),
                launches: &look.launches,
                emoji: look.emoji.clone(),
                chief_relays: &look.chief_relays,
                chief: look.chief,
                question: Value::Null,
                history: page.before,
                usage_limit: Value::Null,
            };
            let source = snapshot.source();
            let ids = turns::turn_ids(&source);
            let end = match &before {
                Some(id) => ids
                    .iter()
                    .position(|turn| turn == id)
                    .ok_or("This part of the conversation is no longer available")?,
                None => ids.len(),
            };
            let start = end.saturating_sub(limit);
            (end > 0).then(|| (start, turns::build(&source, start..end)))
        };
        let Some((start, mut built)) = turns else {
            // Before this page's first turn: the page above it, if any.
            let Some(above) = page.before else {
                return Ok(json!({"turns": [], "older": false}));
            };
            cursor = above;
            page = store.load_before(session, cursor, false)?;
            before = None;
            continue;
        };
        for turn in &mut built {
            let id = turn["id"].as_str().map(|id| format!("p{cursor}{id}"));
            if let Some(id) = id {
                turn["id"] = json!(id);
            }
        }
        return Ok(json!({"turns": built, "older": start > 0 || page.before.is_some()}));
    }
}

fn saved_snapshot(saved: &Saved) -> Snapshot<'_> {
    Snapshot {
        usage_limit: crate::conversation::mobile_usage_state(
            saved.id,
            &saved.harness,
            saved.settings.model.as_deref(),
            &saved.settings,
            saved.settings.usage_limit.as_ref(),
            false,
            saved.cwd.starts_with("remote://"),
        ),
        rows: &saved.rows,
        turns: &saved.settings.turns,
        cwd: &saved.cwd,
        exec_cwd: saved.settings.execution_cwd(&saved.cwd),
        harness: &saved.harness,
        model: saved.settings.model.clone(),
        busy: false,
        waiting: None,
        mono: saved.mono.clone(),
        pending: Vec::new(),
        launches: &saved.launches,
        emoji: saved.emoji.clone(),
        chief_relays: &saved.chief_relays,
        chief: saved.chief,
        question: Value::Null,
        history: saved.history,
    }
}

fn message_text(params: &Value) -> Result<String, String> {
    let text = params["text"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let attached = params["attachments"]
        .as_array()
        .is_some_and(|a| !a.is_empty());
    if (text.is_empty() && !attached) || text.len() > MAX_MESSAGE {
        return Err("Enter a message under 100,000 characters".into());
    }
    Ok(text)
}

/// The account a phone picked for a running conversation, checked as a new
/// session's pick is: `None` when it did not ask for a switch (`switchAccount`),
/// whatever `providerAccountId` says.
fn mobile_account_pick(
    kind: Kind,
    params: &Value,
    cx: &App,
) -> Result<Option<monocode_core::accounts::Profile>, String> {
    if params.get("switchAccount") != Some(&Value::Bool(true)) {
        return Ok(None);
    }
    let Some(id) = params.get("providerAccountId").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let unavailable =
        || "Account is no longer available. Choose another account in the model picker.";
    let id = id.as_str().ok_or_else(unavailable)?;
    if id == monocode_core::accounts::DEFAULT {
        return Ok(Some(Default::default()));
    }
    if !monocode_core::accounts::supports_profiles(kind) {
        return Err("This provider does not support account switching".into());
    }
    let center = crate::accounts::get(cx).ok_or_else(unavailable)?;
    let center = center.read(cx);
    if center.book.exists(kind, id) {
        Ok(Some(center.profile(id)))
    } else {
        Err(unavailable().into())
    }
}

/// A model sheet's settings, keeping only well-formed ones.
fn model_settings(params: &Value) -> HashMap<String, String> {
    params["modelSettings"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| {
            let value = value.as_str()?;
            (key.len() <= 64 && value.len() <= 64).then(|| (key.clone(), value.to_owned()))
        })
        .collect()
}

fn mobile_settings_of(settings: &Settings) -> HashMap<String, String> {
    let mut values = settings.model_settings.clone();
    if let Some(effort) = &settings.effort {
        values.insert("effort".into(), effort.clone());
    }
    values.insert("fast".into(), settings.fast.to_string());
    if let Some(thinking) = settings.thinking {
        values.insert("thinking".into(), thinking.to_string());
    }
    values
}

fn title_case(value: &str) -> String {
    let mut chars = value.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// A catalog model as the phone's model sheet lists it, with its settings.
fn catalog_model(kind: Kind, model: monocode_core::catalog::Model) -> Value {
    let toggle = |id: &str, label: &str| {
        json!({
            "id": id, "label": label, "kind": "toggle", "value": "false",
            "options": [{"value": "true", "label": "On"}, {"value": "false", "label": "Off"}],
        })
    };
    let mut settings = Vec::new();
    if !model.efforts.is_empty() {
        settings.push(json!({
            "id": "effort",
            "label": "Reasoning",
            "kind": "select",
            "value": model.default_effort.clone().or_else(|| model.efforts.first().cloned()).unwrap_or_default(),
            "options": model.efforts.iter().map(|e| json!({"value": e, "label": title_case(e)})).collect::<Vec<_>>(),
        }));
    }
    if model.fast {
        settings.push(toggle("fast", "Fast"));
    }
    if model.thinking {
        settings.push(toggle("thinking", "Thinking"));
    }
    for control in &model.controls {
        let is_toggle = control.choices.len() == 2
            && control
                .choices
                .iter()
                .all(|(value, _)| value == "true" || value == "false");
        settings.push(json!({
            "id": control.id,
            "label": control.name,
            "kind": if is_toggle { "toggle" } else { "select" },
            "value": control.current,
            "options": control.choices.iter().map(|(value, label)| json!({"value": value, "label": label})).collect::<Vec<_>>(),
        }));
    }
    json!({
        "id": mobile_catalog::model_id(kind, Some(&model.id)),
        "harness": kind.id(),
        "name": pickers::model_display_name(kind, &model.id, &model.name).to_string(),
        "settings": settings,
    })
}

/// The model a provider picked by the phone starts with: project, then Settings.
fn explicit_model(prefs: &crate::settings::Preferences, cwd: &str, kind: Kind) -> Option<String> {
    new_chat_choice::NewChatChoice::explicit(prefs, cwd, kind)
        .model
        .and_then(|model| monocode_core::store::native_model(&model, kind.id()))
}

/// Why a notice is dropped before any push: a session that is neither a
/// Mono's nor started remotely (from a phone or the web; the desktop's own
/// turns stay on the desktop), or one the user is looking at in the active
/// window. None means send. Whether a host exists matters only to the phone
/// push (`send_mobile_notice`), never to the web push: the host is opened at
/// startup whether or not a phone is paired.
fn mobile_notice_suppressed(
    is_mono: bool,
    from_phone: bool,
    watching: bool,
) -> Option<&'static str> {
    if !is_mono && !from_phone {
        Some("not started remotely")
    } else if watching {
        Some("watching")
    } else {
        None
    }
}

/// The model a phone-started session gets: the phone's own pick, else the
/// project then Settings model of an explicit provider, else the new-chat default.
fn start_model(
    prefs: &crate::settings::Preferences,
    cwd: &str,
    chosen: Option<Kind>,
    requested: Option<String>,
    default_model: Option<String>,
) -> Option<String> {
    match (chosen, requested) {
        (Some(kind), Some(model)) if model.len() <= 256 => {
            monocode_core::store::native_model(&model, kind.id())
        }
        (Some(kind), _) => explicit_model(prefs, cwd, kind),
        _ => default_model,
    }
}

/// Providers the phone's model sheet leaves out. Remote projects list them all,
/// as the desktop model picker does.
fn hidden_providers(prefs: &crate::settings::Preferences, cwd: &str) -> Vec<String> {
    if monocode_core::remote::parse_remote_path(cwd).is_some() {
        return Vec::new();
    }
    prefs.hidden_for(cwd)
}

mod attachment;
#[cfg(test)]
mod attachment_tests;
mod browser_setup;
mod chief_start;
#[cfg(test)]
mod cloud_lifecycle_tests;
mod cloud_settings;
mod cloud_start;
#[cfg(test)]
mod cloud_start_tests;
#[cfg(test)]
mod cloud_tests;
#[cfg(test)]
mod mono_sessions_tests;
pub(super) mod outcomes;
mod queue;
#[cfg(test)]
mod queue_tests;
mod slash;
mod vault;
mod workflows;
#[cfg(test)]
mod workflows_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use monocode_core::mobile::{DeviceKind, Permission};

    /// F-85: the push suppression rule, over the cases that matter.
    #[test]
    fn push_notices_follow_the_visible_session_and_phone_started_rule() {
        let suppressed = mobile_notice_suppressed;
        // Arguments: is_mono, from_phone, watching. A turn started from the
        // web is recorded in `started` like a phone's, so `from_phone`.
        assert_eq!(
            suppressed(false, true, false),
            None,
            "a phone or web-started turn is sent"
        );
        assert_eq!(
            suppressed(true, false, false),
            None,
            "a Mono's message is sent"
        );
        assert_eq!(
            suppressed(false, false, false),
            Some("not started remotely"),
            "a desktop-started turn is not"
        );
        assert_eq!(
            suppressed(false, true, true),
            Some("watching"),
            "a visible session is not"
        );
        assert_eq!(
            suppressed(true, false, true),
            Some("watching"),
            "a visible Mono chat is not"
        );
    }

    /// F-85: a finish ends the phone's turn even when no notice is sent, while
    /// another category leaves it alone.
    #[gpui::test]
    fn a_finish_clears_the_phone_started_turn_with_no_host(cx: &mut gpui::TestAppContext) {
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                let summary = shell.session_metadata(id, cx).summary.clone();
                assert!(shell.mobile.host.is_none());
                shell.mobile.started.insert(id);
                shell.notify_mobile(&summary, "agentInput", "Needs you", cx);
                assert!(shell.mobile.started.contains(&id));
                shell.notify_mobile(&summary, "agentFinished", "Done", cx);
                assert!(!shell.mobile.started.contains(&id));
            })
            .unwrap();
    }

    fn phone() -> DeviceContext {
        DeviceContext {
            id: "device".into(),
            kind: DeviceKind::Phone,
            permission: Permission::Control,
            projects: None,
            monos: None,
        }
    }

    fn web(projects: Option<Vec<String>>, monos: Option<Vec<String>>) -> DeviceContext {
        DeviceContext {
            id: "web".into(),
            kind: DeviceKind::Web,
            permission: Permission::Control,
            projects,
            monos,
        }
    }

    #[gpui::test]
    fn web_devices_edit_the_folders_of_shared_projects_through_the_sidebars_groups(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, a, b) = super::super::tests::window(cx);
        let (path, folder) = window
            .update(cx, |shell, _, cx| {
                let project_of = |shell: &Shell, id: i64| {
                    let key = monocode_core::files::path_key(&shell.session_summaries[&id].cwd);
                    shell
                        .mobile_projects(cx)
                        .into_iter()
                        .find(|p| monocode_core::files::path_key(p) == key)
                        .unwrap()
                };
                let (path, other) = (project_of(shell, a), project_of(shell, b));
                let (project, other_project) = (project_id(&path), project_id(&other));
                let other_project_id = other_project.clone();
                let (wire_a, wire_b) = (shell.mobile_session_id(a), shell.mobile_session_id(b));
                let device = web(None, None);
                let run = |shell: &mut Shell,
                           device: &DeviceContext,
                           method: &str,
                           params: Value,
                           cx: &mut Context<Shell>| {
                    shell.mobile_folder_command(device, method, &params, cx)
                };

                // Create: the sidebar's groups change, with the given name.
                let reply = run(
                    shell,
                    &device,
                    "folder.create",
                    json!({"projectId": project, "conversationIds": [wire_a], "name": "Docs"}),
                    cx,
                )
                .unwrap();
                let folder = reply["folderId"].as_str().unwrap().to_owned();
                let groups = shell.groups_of_project(&path);
                assert_eq!(groups.folder(&folder).unwrap().name, "Docs");
                assert_eq!(groups.folder_of(a).unwrap().id, folder);

                // The published catalog carries it, scoped like the sessions.
                let work = shell.mobile_catalog_work(cx);
                let (catalog, _, _) = cx
                    .foreground_executor()
                    .block_test(work)
                    .expect("the catalog builds");
                let mut visible = catalog.clone();
                policy::filter_reply(&device, "workspace.list", &mut visible);
                let wire = visible["folders"][0].clone();
                assert_eq!(wire["name"], "Docs");
                assert_eq!(wire["projectId"], project);
                assert_eq!(wire["sessionIds"], json!([wire_a]));
                assert_eq!(wire["collapsed"], false);
                let mut other_device = catalog.clone();
                policy::filter_reply(
                    &web(Some(vec![other_project.clone()]), None),
                    "workspace.list",
                    &mut other_device,
                );
                assert!(other_device["folders"].as_array().unwrap().is_empty());
                let mut phone_view = catalog;
                policy::filter_reply(&phone(), "workspace.list", &mut phone_view);
                assert!(phone_view.get("folders").is_none());

                // Rename, move out and in, and ungroup.
                run(
                    shell,
                    &device,
                    "folder.rename",
                    json!({"projectId": project, "folderId": folder, "name": "Specs"}),
                    cx,
                )
                .unwrap();
                assert_eq!(
                    shell.groups_of_project(&path).folder(&folder).unwrap().name,
                    "Specs"
                );
                run(
                    shell,
                    &device,
                    "folder.move",
                    json!({"projectId": project, "conversationId": wire_a, "folderId": null}),
                    cx,
                )
                .unwrap();
                assert!(shell.groups_of_project(&path).folders.is_empty());
                run(
                    shell,
                    &device,
                    "folder.create",
                    json!({"projectId": project, "conversationIds": [wire_a]}),
                    cx,
                )
                .unwrap();
                let second = shell.groups_of_project(&path).folders[0].id.clone();
                assert_eq!(shell.groups_of_project(&path).folders[0].name, "New folder");
                run(
                    shell,
                    &device,
                    "folder.delete",
                    json!({"projectId": project, "folderId": second}),
                    cx,
                )
                .unwrap();
                assert!(shell.groups_of_project(&path).folders.is_empty());
                run(
                    shell,
                    &device,
                    "folder.create",
                    json!({"projectId": project, "conversationIds": [wire_a], "name": "Keep"}),
                    cx,
                )
                .unwrap();

                // Refusals: a folder that is not there, invalid input, a session of
                // another project, and a project the device does not share.
                let missing = run(
                    shell,
                    &device,
                    "folder.delete",
                    json!({"projectId": project, "folderId": "nope"}),
                    cx,
                );
                assert_eq!(missing, Err(Failure::from("Folder not found")));
                assert!(
                    run(
                        shell,
                        &device,
                        "folder.rename",
                        json!({"projectId": project, "folderId": "x", "name": " "}),
                        cx
                    )
                    .is_err()
                );
                let foreign = run(
                    shell,
                    &device,
                    "folder.create",
                    json!({"projectId": project, "conversationIds": [wire_b]}),
                    cx,
                );
                assert_eq!(
                    foreign,
                    Err(Failure::from("Session is not in this project"))
                );
                let denied = Err(policy::Code::NotSelected.failure());
                let narrowed = web(Some(vec![other_project]), None);
                let by_project = json!({"projectId": project, "conversationIds": [wire_a]});
                assert_eq!(
                    run(shell, &narrowed, "folder.create", by_project, cx),
                    denied
                );
                assert_eq!(
                    run(
                        shell,
                        &narrowed,
                        "folder.delete",
                        json!({"projectId": project, "folderId": "x"}),
                        cx
                    ),
                    denied
                );
                // A session that is not in the catalog (no messages yet) is not the device's to file.
                let unlisted = run(
                    shell,
                    &device,
                    "folder.create",
                    json!({"projectId": other_project_id, "conversationIds": [wire_b]}),
                    cx,
                );
                assert_eq!(
                    unlisted,
                    Err(Failure::from("Session is no longer available"))
                );

                // A folder of another shared project is not found under this one.
                shell
                    .groups
                    .entry(other.clone())
                    .or_default()
                    .create_folder(&[b], "f2".into());
                let before = shell.groups_of_project(&other);
                for (method, params) in [
                    (
                        "folder.rename",
                        json!({"projectId": project, "folderId": "f2", "name": "X"}),
                    ),
                    (
                        "folder.delete",
                        json!({"projectId": project, "folderId": "f2"}),
                    ),
                    (
                        "folder.move",
                        json!({"projectId": project, "conversationId": wire_a, "folderId": "f2"}),
                    ),
                ] {
                    let answer = run(shell, &device, method, params, cx);
                    assert_eq!(answer, Err(Failure::from("Folder not found")), "{method}");
                }
                assert_eq!(shell.groups_of_project(&other), before);
                shell.groups.remove(&other);
                let folder = shell.groups_of_project(&path).folders[0].id.clone();
                (path, folder)
            })
            .unwrap();
        // The change was saved through the sidebar's write queue.
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                let saved = locked(&shell.store).unwrap().groups(&path).unwrap();
                assert_eq!(saved, shell.groups_of_project(&path));
                assert_eq!(saved.folder(&folder).unwrap().name, "Keep");
                assert_eq!(saved.folder(&folder).unwrap().session_ids, [a]);
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_publish_asked_for_during_another_is_kept_for_after(cx: &mut gpui::TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, _| {
                assert!(shell.claim_publish());
                assert!(!shell.mobile.republish);
                // Asked for while the first runs: refused now, remembered.
                assert!(!shell.claim_publish());
                assert!(shell.mobile.republish);
                shell.mobile.publishing = false;
                assert!(std::mem::take(&mut shell.mobile.republish));
                assert!(shell.claim_publish());
            })
            .unwrap();
    }

    #[gpui::test]
    fn selection_is_enforced_for_sessions_projects_and_monos(cx: &mut gpui::TestAppContext) {
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                let session = shell.session_summaries.get(&id).unwrap().clone();
                let key = monocode_core::files::path_key(&session.cwd);
                let own = shell
                    .mobile_projects(cx)
                    .iter()
                    .find(|p| monocode_core::files::path_key(p) == key)
                    .map(|p| project_id(p))
                    .expect("the session lives in a rail project");
                let conversation = shell.mobile_session_id(id);
                let denied = Some(policy::Code::NotSelected.failure());
                let other = web(Some(vec!["other".into()]), None);
                let own_only = web(Some(vec![own.clone()]), None);
                let none = web(Some(vec![]), None);

                // Default phone: exactly as before.
                assert!(matches!(
                    shell.mobile_target(&conversation, &phone(), cx),
                    Ok(Target::Session(found)) if found == id
                ));
                assert!(shell.mobile_project_path(&own, &phone(), cx).is_ok());
                // Read, older, watch start and send all resolve through the target.
                for device in [&other, &none] {
                    assert_eq!(shell.mobile_target(&conversation, device, cx).err(), denied);
                    assert_eq!(shell.mobile_project_path(&own, device, cx).err(), denied);
                    // Every session.* command goes through the same check.
                    for method in ["session.cancel", "session.rename", "session.configure"] {
                        let params = json!({"conversationId": conversation, "title": "t"});
                        assert_eq!(
                            shell
                                .mobile_session_command(device, method, &params, window, cx)
                                .err(),
                            denied,
                            "{method}"
                        );
                    }
                }
                assert!(matches!(
                    shell.mobile_target(&conversation, &own_only, cx),
                    Ok(Target::Session(found)) if found == id
                ));
                assert_eq!(
                    shell.mobile_project_path(&own, &own_only, cx),
                    shell.mobile_project_path(&own, &phone(), cx)
                );
                // A mono outside the selection is refused before it is looked up.
                let narrowed = web(None, Some(vec!["m1".into()]));
                assert_eq!(shell.mobile_target("mono:m2", &narrowed, cx).err(), denied);
                assert_eq!(
                    shell.mobile_target("mono:m1", &narrowed, cx).err(),
                    Some(Failure::from("Mono is no longer available"))
                );
                assert_eq!(
                    shell.mobile_target("mono:m2", &phone(), cx).err(),
                    Some(Failure::from("Mono is no longer available"))
                );
            })
            .unwrap();
    }

    /// Sends a request through the app's own routing and returns its answer
    /// when the handler gave one at once (every refusal does).
    fn ask(
        shell: &mut Shell,
        window: &mut Window,
        cx: &mut Context<Shell>,
        device: &DeviceContext,
        method: &str,
        params: Value,
    ) -> Option<Result<Value, Failure>> {
        let (request, mut answer) =
            Request::with_receiver(&format!("c-{method}"), method, params, device.clone());
        shell.handle_mobile_request(request, window, cx);
        answer.try_recv().ok()
    }

    /// The web asks `models.list` with no scope (transcript model names, default-model settings,
    /// the Mono editor), which the protocol allows. It used to fail with "Project is no longer
    /// available" on every call.
    #[gpui::test]
    fn an_unscoped_model_list_answers_with_the_desktop_wide_catalog(cx: &mut gpui::TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let mut answers = Vec::new();
        window
            .update(cx, |shell, window, cx| {
                for (device, params) in [
                    (web(None, None), json!({})),
                    (web(None, None), json!({"projectId": ""})),
                    (web(Some(vec!["other".into()]), None), json!({})),
                ] {
                    let (request, answer) =
                        Request::with_receiver("c-models", "models.list", params, device);
                    shell.handle_mobile_request(request, window, cx);
                    answers.push(answer);
                }
            })
            .unwrap();
        cx.run_until_parked();
        for mut answer in answers {
            let catalog = answer
                .try_recv()
                .expect("answered")
                .expect("an unscoped models.list succeeds");
            assert!(catalog["models"].is_array(), "{catalog}");
            assert!(catalog["harnesses"].is_array(), "{catalog}");
            assert!(catalog["current"]["harness"].is_string(), "{catalog}");
            assert!(catalog.get("providerAccountId").is_none());
        }
    }

    #[gpui::test]
    fn file_prepare_is_routed_to_its_own_handler_and_refuses_at_once_without_a_web_server(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                // No web pairing in a test shell: the answer is the handler's own, not the generic command path's.
                for device in [
                    web(None, None),
                    DeviceContext {
                        permission: Permission::Read,
                        ..web(None, None)
                    },
                ] {
                    let answer = ask(
                        shell,
                        window,
                        cx,
                        &device,
                        "file.prepare",
                        json!({"path": "/tmp/report.txt"}),
                    );
                    assert_eq!(
                        answer,
                        Some(Err(Failure::from(
                            "This desktop is not connected to the web server"
                        )))
                    );
                }
            })
            .unwrap();
    }

    #[gpui::test]
    fn commands_run_needs_control_and_switches_the_mode_of_the_session(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                let conversation = shell.mobile_session_id(id);
                // A command ID is a receipt: each call gets its own.
                let mut calls = 0;
                let mut run = |shell: &mut Shell,
                               window: &mut Window,
                               cx: &mut Context<Shell>,
                               device: &DeviceContext,
                               params: Value| {
                    calls += 1;
                    let (request, mut answer) = Request::with_receiver(
                        &format!("run-{calls}"),
                        "commands.run",
                        params,
                        device.clone(),
                    );
                    shell.handle_mobile_request(request, window, cx);
                    answer.try_recv().ok()
                };
                let reader = DeviceContext {
                    permission: Permission::Read,
                    ..web(None, None)
                };
                assert_eq!(
                    run(
                        shell,
                        window,
                        cx,
                        &reader,
                        json!({"conversationId": conversation, "command": "plan"})
                    ),
                    Some(Err(policy::Code::ReadOnly.failure()))
                );
                let control = web(None, None);
                // A command with no desktop function, and one outside the menu, are refused.
                for command in ["add-to-folder", "stage", "rm -rf", ""] {
                    let answer = run(
                        shell,
                        window,
                        cx,
                        &control,
                        json!({"conversationId": conversation, "command": command}),
                    );
                    assert!(matches!(answer, Some(Err(_))), "{command}");
                }
                assert_eq!(
                    run(
                        shell,
                        window,
                        cx,
                        &control,
                        json!({"conversationId": conversation, "command": "plan", "enabled": true}),
                    ),
                    Some(Ok(json!({"command": "plan", "active": true})))
                );
                assert!(shell.sessions[&id].read(cx).settings.plan);
                // Operator switches Plan off: the modes are exclusive.
                assert_eq!(
                    run(
                        shell,
                        window,
                        cx,
                        &control,
                        json!({"conversationId": conversation, "command": "operator"})
                    ),
                    Some(Ok(json!({"command": "operator", "active": true})))
                );
                let chat = shell.sessions[&id].read(cx);
                assert!(chat.settings.operator && !chat.settings.plan);
                // A device that did not select the project gets nothing.
                let outside = web(Some(vec!["other".into()]), Some(vec![]));
                assert_eq!(
                    run(
                        shell,
                        window,
                        cx,
                        &outside,
                        json!({"conversationId": conversation, "command": "plan"})
                    ),
                    Some(Err(policy::Code::NotSelected.failure()))
                );
            })
            .unwrap();
    }

    #[test]
    fn a_leading_operator_or_orchestrator_is_a_sensitive_mode_whatever_the_case() {
        use super::slash::leading_sensitive_mode as mode;
        assert_eq!(mode(&json!({"text": "/operator fix it"})), Some("operator"));
        assert_eq!(
            mode(&json!({"text": "  /Orchestrator go"})),
            Some("orchestrator")
        );
        assert_eq!(mode(&json!({"text": "/operator"})), Some("operator"));
        for text in ["/plan x", "/operators x", "use /operator", "hello", ""] {
            assert_eq!(mode(&json!({"text": text})), None, "{text}");
        }
        assert_eq!(mode(&json!({})), None);
    }

    #[gpui::test]
    fn a_message_that_starts_with_operator_needs_control_and_is_audited(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, id, _) = super::super::tests::window(cx);
        let dir =
            std::env::temp_dir().join(format!("monoptah-prefix-audit-{}", std::process::id()));
        let _turn = audit::test_log(&dir);
        window
            .update(cx, |shell, _, cx| {
                let conversation = shell.mobile_session_id(id);
                let _ = cx;
                for (method, params) in [
                    (
                        "conversation.send",
                        json!({"conversationId": conversation, "text": "/operator hi"}),
                    ),
                    (
                        "session.start",
                        json!({"projectId": "p", "text": "/orchestrator hi"}),
                    ),
                ] {
                    let reader = DeviceContext {
                        permission: Permission::Read,
                        ..web(None, None)
                    };
                    let (request, _) =
                        Request::with_receiver("g-read", method, params.clone(), reader);
                    assert_eq!(
                        shell.mobile_guard_prefixed_mode(&request),
                        Err(policy::Code::ReadOnly.failure()),
                        "{method}"
                    );
                    let (request, _) =
                        Request::with_receiver("g-ctl", method, params, web(None, None));
                    assert_eq!(
                        shell.mobile_guard_prefixed_mode(&request),
                        Ok(()),
                        "{method}"
                    );
                }
                // An ordinary message is not a mode switch and writes nothing.
                let (request, _) = Request::with_receiver(
                    "g-plain",
                    "conversation.send",
                    json!({"conversationId": conversation, "text": "hello"}),
                    web(None, None),
                );
                assert_eq!(shell.mobile_guard_prefixed_mode(&request), Ok(()));
            })
            .unwrap();
        let lines = audit::read_recent(&dir, 100);
        let _ = std::fs::remove_dir_all(&dir);
        let of = |command: &str, outcome: &str| {
            lines
                .iter()
                .filter(|l| {
                    l["method"] == "commands.run"
                        && l["command"] == command
                        && l["outcome"] == outcome
                })
                .count()
        };
        assert_eq!(of("operator", "ok"), 1);
        assert_eq!(of("operator", "denied:read_only"), 1);
        assert_eq!(of("orchestrator", "ok"), 1);
        assert_eq!(of("orchestrator", "denied:read_only"), 1);
        assert!(lines.iter().all(|l| l["commandId"] != "g-plain"));
    }

    #[gpui::test]
    fn a_read_only_device_cannot_update_the_app_but_may_read_its_version(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::super::remote_update::{Override, testing::Fake};
        let (window, _, _) = super::super::tests::window(cx);
        let fake = Fake::new("0.1.0", Some("0.2.0"));
        cx.update(|cx| cx.set_global(Override(fake.clone())));
        window
            .update(cx, |shell, window, cx| {
                let reader = DeviceContext {
                    permission: Permission::Read,
                    ..web(None, None)
                };
                let denied = ask(
                    shell,
                    window,
                    cx,
                    &reader,
                    "desktop.update",
                    json!({"confirm": true}),
                );
                assert_eq!(denied, Some(Err(policy::Code::ReadOnly.failure())));
            })
            .unwrap();
        cx.run_until_parked();
        assert!(fake.installs.lock().unwrap().is_empty());
    }

    #[gpui::test]
    fn host_health_lists_only_the_processes_of_selected_sessions(cx: &mut gpui::TestAppContext) {
        use monocode_core::host_health::{Health, Measurement};
        use monocode_core::resources::OwnedProcess;
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                let session = shell.session_summaries.get(&id).unwrap().clone();
                let key = monocode_core::files::path_key(&session.cwd);
                let own = shell
                    .mobile_projects(cx)
                    .iter()
                    .find(|p| monocode_core::files::path_key(p) == key)
                    .map(|p| project_id(p))
                    .expect("the session lives in a rail project");
                let wire = shell.mobile_session_id(id);
                let health = Health {
                    high_usage: true,
                    reasons: vec![monocode_core::resources::Reason::Cpu],
                    measurement: Measurement {
                        cpu_percent: Some(97.),
                        processes: vec![OwnedProcess {
                            pid: 7,
                            identity: "7:1:1".into(),
                            session: id,
                            command: "cargo build --secret-flag".into(),
                            cpu_percent: 120.,
                            memory_bytes: 1 << 30,
                            agent: false,
                        }],
                        ..Measurement::default()
                    },
                };
                let listed = |shell: &mut Shell, selection: Option<Vec<String>>, cx: &App| {
                    shell.host_health_value(&health, &web(selection, None), cx)["processes"].clone()
                };
                // No selection and the session's own project: listed under the wire id, by name only.
                for selection in [None, Some(vec![own.clone()])] {
                    let processes = listed(shell, selection, cx);
                    assert_eq!(processes[0]["sessionId"], json!(wire));
                    assert_eq!(processes[0]["name"], "cargo");
                    assert!(!processes.to_string().contains("secret-flag"));
                }
                // Other projects, or none at all: the machine's numbers stay, the processes go.
                for selection in [Some(vec!["other".to_owned()]), Some(vec![])] {
                    assert_eq!(listed(shell, selection, cx), json!([]));
                }
                let value = shell.host_health_value(&health, &web(Some(vec![]), None), cx);
                assert_eq!(value["cpuPercent"], 97.);
                assert_eq!(value["highUsage"]["active"], true);
                // A Mono's own session follows the Mono selection (H-02), as `mobile_target` does.
                let monos = shell.monos.clone().unwrap();
                let owner = monos.update(cx, |monos, _| {
                    let mono = monos.roster.create(Vec::new()).id.clone();
                    monos.roster.get_mut(&mono).unwrap().session_id = Some(id);
                    mono
                });
                for (monos, shown) in [
                    (Some(vec!["other".to_owned()]), false),
                    (Some(vec![]), false),
                    (Some(vec![owner]), true),
                    (None, true),
                ] {
                    let processes =
                        shell.host_health_value(&health, &web(None, monos), cx)["processes"]
                            .clone();
                    assert_eq!(processes.as_array().is_some_and(|p| !p.is_empty()), shown);
                }
            })
            .unwrap();
    }

    #[gpui::test]
    fn every_method_that_names_a_project_session_or_mono_checks_the_selection(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                let session = shell.session_summaries.get(&id).unwrap().clone();
                let key = monocode_core::files::path_key(&session.cwd);
                let own = shell
                    .mobile_projects(cx)
                    .iter()
                    .find(|p| monocode_core::files::path_key(p) == key)
                    .map(|p| project_id(p))
                    .expect("the session lives in a rail project");
                let conversation = shell.mobile_session_id(id);
                let denied = Some(Err(policy::Code::NotSelected.failure()));
                let by_session = json!({"conversationId": conversation, "title": "t", "text": "hi",
                    "requestId": "r", "decision": "allow", "token": "t", "enabled": true,
                    "before": "", "answers": [], "archived": true});
                let by_project = json!({"projectId": own, "path": "a.txt", "query": "a",
                    "action": "stageAll", "text": "hi"});
                let by_mono = json!({"monoId": "m1", "file": "soul"});
                let session_methods = [
                    "conversation.read",
                    "conversation.older",
                    "conversation.send",
                    "session.configure",
                    "session.rename",
                    "session.archive",
                    "session.delete",
                    "session.cancel",
                    "session.answerQuestion",
                    "session.keepQuestionOpen",
                    "session.resumeUsage",
                    "session.resumeUsageAtReset",
                    "models.list",
                    "commands.list",
                    "commands.run",
                ];
                let project_methods = [
                    "session.start",
                    "project.worktrees",
                    "project.changes",
                    "project.files",
                    "project.file",
                    "project.search",
                    "project.git",
                    "project.gitAction",
                ];
                let mono_methods = [
                    "mono.profile",
                    "mono.board",
                    "mono.boardUpdate",
                    "mono.actionLog",
                    "mono.runAction",
                    "mono.update",
                    "mono.delete",
                    "mono.reset",
                    "mono.file",
                    "mono.emoji",
                    "mono.saveFile",
                    "mono.browserApprovals",
                ];
                // Neither the project nor the Mono is selected, or nothing is.
                for device in [
                    web(Some(vec!["other".into()]), Some(vec!["other".into()])),
                    web(Some(vec![]), Some(vec![])),
                ] {
                    for method in session_methods {
                        let answer = ask(shell, window, cx, &device, method, by_session.clone());
                        assert_eq!(answer, denied, "{method}");
                    }
                    for method in project_methods {
                        let answer = ask(shell, window, cx, &device, method, by_project.clone());
                        assert_eq!(answer, denied, "{method}");
                    }
                    for method in mono_methods {
                        let answer = ask(shell, window, cx, &device, method, by_mono.clone());
                        assert_eq!(answer, denied, "{method}");
                    }
                    // A model list for a project, and a watch on the session.
                    let answer = ask(shell, window, cx, &device, "models.list", by_project.clone());
                    assert_eq!(answer, denied, "models.list by project");
                    let (start, mut accepted) =
                        WatchStart::with_receiver(&conversation, device.clone());
                    shell.start_mobile_watch(start, cx);
                    assert_eq!(accepted.try_recv().ok(), Some(Err(policy::Code::NotSelected.failure())));
                    assert!(shell.mobile.watches.is_empty());
                    // A Mono document of an unselected Mono is not offered.
                    let answer = ask(shell, window, cx, &device, "mono.document", json!({"documentId": "d"}));
                    assert!(matches!(answer, Some(Err(_))));
                    // The approval answer, with the remote flag forced on.
                    let params = json!({"conversationId": conversation, "requestId": "r", "decision": "allow"});
                    assert_eq!(
                        approvals::dispatch_with(shell, &device, "c", &params, true, cx),
                        Err(policy::Code::NotSelected.failure())
                    );
                }
                // The selected project and session still resolve for a narrowed device.
                let own_only = web(Some(vec![own.clone()]), None);
                let answer = ask(shell, window, cx, &own_only, "project.worktrees", by_project.clone());
                assert_ne!(answer, denied);
            })
            .unwrap();
    }

    const TABS_VISUAL: &str = "const s=visual.state({tab:0});return () => visual.column([visual.tabs(['Bar','Line','Area'],s.tab,i=>s.tab=i),visual.text('tab '+s.tab)]);";

    fn tap(
        window: &gpui::WindowHandle<Shell>,
        cx: &mut gpui::TestAppContext,
        device: &DeviceContext,
        params: Value,
    ) -> Result<Value, Failure> {
        let (request, mut answer) =
            Request::with_receiver("c-visual", "visual.dispatch", params, device.clone());
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        answer.try_recv().expect("visual.dispatch answered")
    }

    fn web_device(id: &str, permission: Permission) -> DeviceContext {
        DeviceContext {
            id: id.into(),
            permission,
            ..web(None, None)
        }
    }

    /// Asks and waits for an answer that a worker may give.
    fn ask_parked(
        window: &gpui::WindowHandle<Shell>,
        cx: &mut gpui::TestAppContext,
        device: &DeviceContext,
        method: &str,
        params: Value,
    ) -> Result<Value, Failure> {
        let (request, mut answer) =
            Request::with_receiver(&format!("c-{method}"), method, params, device.clone());
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        answer.try_recv().expect("the cloud settings call answered")
    }

    /// Cloud settings are the web's, for a Control device, and a remote device can neither name a
    /// token nor widen what it may change (H-03, G4, H1).
    #[gpui::test]
    fn cloud_settings_refuse_phones_readers_limited_devices_and_token_fields(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let methods = [
            ("cloudSettings.get", json!({})),
            ("cloudSettings.update", json!({"copyInstructions": false})),
            ("cloudSettings.removePlan", json!({"accountId": "a1"})),
            (
                "cloudSettings.removeAccount",
                json!({"accountId": "a1", "planId": "plan-1", "deleteSandboxes": false}),
            ),
        ];
        for (method, params) in &methods {
            let refused = ask_parked(&window, cx, &phone(), method, params.clone()).unwrap_err();
            assert_eq!(
                policy::code_of_failure(&refused),
                Some(policy::Code::Unsupported),
                "{method}"
            );
        }
        let reader = web_device("reader", Permission::Read);
        for (method, params) in &methods[1..] {
            let refused = ask_parked(&window, cx, &reader, method, params.clone()).unwrap_err();
            assert_eq!(
                policy::code_of_failure(&refused),
                Some(policy::Code::ReadOnly),
                "{method}"
            );
        }
        // What is global (the kit, the Docker accounts) is not for a device limited to some projects.
        let limited = web(Some(vec!["only".into()]), None);
        for (method, params) in [
            ("cloudSettings.update", json!({"copyInstructions": false})),
            ("cloudSettings.removePlan", json!({"accountId": "a1"})),
        ] {
            let refused = ask_parked(&window, cx, &limited, method, params).unwrap_err();
            assert_eq!(
                policy::code_of_failure(&refused),
                Some(policy::Code::NotSelected),
                "{method}"
            );
        }
        // A token, a new account or anything else outside the allow-list is forbidden, and
        // nothing changes.
        let before = window
            .update(cx, |shell, _, _| {
                shell.workspace.preferences.cloud_kit.clone()
            })
            .unwrap();
        let token = concat!("dckr_pat_", "exampleTokenValue1234567890");
        for params in [
            json!({"copyInstructions": false, "token": token}),
            json!({"copyInstructions": false, "dockerId": "mallory", "pat": token}),
            json!({"projectId": "p", "codespace": {"baseRef": token}}),
            json!({"projectId": "p", "dockerAccount": token}),
        ] {
            let refused = ask_parked(
                &window,
                cx,
                &web(None, None),
                "cloudSettings.update",
                params.clone(),
            )
            .unwrap_err();
            assert!(
                policy::code_of_failure(&refused) == Some(policy::Code::Forbidden)
                    || refused.error == "Invalid mobile parameters",
                "{params}"
            );
            assert!(!refused.error.contains("dckr_pat_"));
        }
        let after = window
            .update(cx, |shell, _, _| {
                shell.workspace.preferences.cloud_kit.clone()
            })
            .unwrap();
        assert_eq!(before, after);
        // Turning the kit on needs the notice accepted, in the same call.
        let refused = ask_parked(
            &window,
            cx,
            &web(None, None),
            "cloudSettings.update",
            json!({"copyClaudeSetup": true}),
        )
        .unwrap_err();
        assert!(refused.error.contains("accept the notice"));
        let state = ask_parked(
            &window,
            cx,
            &web(None, None),
            "cloudSettings.update",
            json!({"copyClaudeSetup": true, "acknowledgeNotice": true}),
        )
        .unwrap();
        assert_eq!(state["copyClaudeSetup"]["enabled"], true);
        assert_eq!(state["copyClaudeSetup"]["noticeAccepted"], true);
        assert!(!state.to_string().contains("dckr_"));
        let kit = window
            .update(cx, |shell, _, _| {
                shell.workspace.preferences.cloud_kit.clone()
            })
            .unwrap();
        assert!(kit.enabled && kit.notice_acknowledged);
    }

    #[gpui::test]
    fn a_web_devices_visual_taps_run_in_its_own_runtime_and_leave_the_desktop_alone(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, id, _) = super::super::tests::window(cx);
        let document = monocode_core::visual::VisualDocument {
            id: "tabs".into(),
            title: "Tabs".into(),
            source: TABS_VISUAL.into(),
        };
        let conversation = window
            .update(cx, |shell, _, _| {
                let row = |role: &str, text: String| Row {
                    role: role.into(),
                    text,
                    first: true,
                    sent_at: None,
                };
                locked(&shell.store)
                    .unwrap()
                    .write_rows(
                        id,
                        0,
                        &[
                            row("user", "show tabs".into()),
                            row("visual", serde_json::to_string(&document).unwrap()),
                        ],
                    )
                    .unwrap();
                // Read from the saved rows, as a conversation that is not open.
                shell.sessions.remove(&id);
                shell.mobile_session_id(id)
            })
            .unwrap();
        let first = serde_json::to_value(
            monocode_core::visual::VisualRuntime::new(TABS_VISUAL)
                .unwrap()
                .render()
                .unwrap(),
        )
        .unwrap();
        let handler = first["children"][0]["handler"].as_str().unwrap().to_owned();
        let params = |handler: &str, value: Value| json!({"conversationId": conversation, "itemId": "r1", "documentId": "tabs", "handler": handler, "value": value});
        let control = web_device("tab-control", Permission::Control);
        let viewer = web_device("tab-viewer", Permission::Read);

        // A tap on a tab answers the changed tree.
        let moved = tap(&window, cx, &control, params(&handler, json!(2))).unwrap();
        assert_eq!(moved["reset"], false);
        assert_eq!(moved["tree"]["children"][0]["selected"], 2);
        assert_eq!(moved["tree"]["children"][1]["text"], "tab 2");
        // A Viewer device may tap too, and its runtime is its own: the first tap of the other device did not move it.
        let other = tap(&window, cx, &viewer, params(&handler, json!(1))).unwrap();
        assert_eq!(other["reset"], false);
        assert_eq!(other["tree"]["children"][1]["text"], "tab 1");
        // The device lost its view (reopened chat, another tab) and taps with the first render's handler again: the
        // tap is applied on a fresh runtime, not dropped as stale.
        let reopened = tap(&window, cx, &control, params(&handler, json!(1))).unwrap();
        assert_eq!(reopened["reset"], false);
        assert_eq!(reopened["tree"]["children"][1]["text"], "tab 1");
        // A handler no runtime has is the only stale one: it gets the first render and `reset`.
        let reset = tap(&window, cx, &control, params("9:9", json!(1))).unwrap();
        assert_eq!(reset["reset"], true);
        assert_eq!(reset["tree"], first);
        // The snapshot every device and the desktop read is still the first render.
        let read = tap_read(&window, cx, &control, &conversation);
        assert_eq!(read["tree"]["children"][1]["text"], "tab 0");
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.mobile.visuals.count("tab-control"), 1);
                assert_eq!(shell.mobile.visuals.count("tab-viewer"), 1);
            })
            .unwrap();
    }

    /// The visual item of the conversation, as `conversation.read` sends it.
    fn tap_read(
        window: &gpui::WindowHandle<Shell>,
        cx: &mut gpui::TestAppContext,
        device: &DeviceContext,
        conversation: &str,
    ) -> Value {
        let (request, mut answer) = Request::with_receiver(
            "c-read",
            "conversation.read",
            json!({"conversationId": conversation}),
            device.clone(),
        );
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        let read = answer.try_recv().expect("read answered").unwrap();
        read["turns"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|turn| turn["items"].as_array().unwrap().iter())
            .find(|item| item["type"] == "visual")
            .cloned()
            .expect("a visual item")
    }

    #[gpui::test]
    fn visual_dispatch_refuses_bad_shapes_unknown_items_other_selections_and_a_flood(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, id, _) = super::super::tests::window(cx);
        let (conversation, own) = window
            .update(cx, |shell, _, cx| {
                let document = monocode_core::visual::VisualDocument {
                    id: "tabs".into(),
                    title: "Tabs".into(),
                    source: TABS_VISUAL.into(),
                };
                let rows = [Row {
                    role: "visual".into(),
                    text: serde_json::to_string(&document).unwrap(),
                    first: true,
                    sent_at: None,
                }];
                locked(&shell.store)
                    .unwrap()
                    .write_rows(id, 0, &rows)
                    .unwrap();
                shell.sessions.remove(&id);
                let key = monocode_core::files::path_key(&shell.session_summaries[&id].cwd);
                let own = shell
                    .mobile_projects(cx)
                    .iter()
                    .find(|p| monocode_core::files::path_key(p) == key)
                    .map(|p| project_id(p))
                    .unwrap();
                (shell.mobile_session_id(id), own)
            })
            .unwrap();
        let device = web_device("tab-refused", Permission::Control);
        let ok = |value: Value| json!({"conversationId": conversation, "itemId": "r0", "documentId": "tabs", "handler": "1:0", "value": value});
        let with = |field: &str, value: Value| {
            let mut params = ok(json!(1));
            params[field] = value;
            params
        };
        let invalid = Err(Failure::from("Invalid visual event"));
        for params in [
            with("extra", json!(true)),
            with("itemId", json!("r1; drop")),
            with("itemId", json!("x0")),
            with("handler", json!("")),
            with("handler", json!("h".repeat(65))),
            with("value", json!({"a": 1})),
            with("value", json!([1])),
            with("value", json!("v".repeat(4097))),
            with("turnId", json!("")),
            json!({"conversationId": conversation, "itemId": "r0", "documentId": "tabs", "handler": "1:0"}),
            json!({"conversationId": conversation, "itemId": "r0", "handler": "1:0", "value": 1}),
            with("documentId", json!("")),
        ] {
            assert_eq!(
                tap(&window, cx, &device, params.clone()),
                invalid,
                "{params}"
            );
        }
        // An item that is not there, and a conversation that is not.
        let gone = Err(Failure::from("This visual is no longer available"));
        assert_eq!(tap(&window, cx, &device, with("itemId", json!("r7"))), gone);
        // The row holds another visual than the one the device names (the rows moved): never that visual's tree.
        assert_eq!(
            tap(&window, cx, &device, with("documentId", json!("other"))),
            gone
        );
        assert!(tap(&window, cx, &device, with("conversationId", json!("nope"))).is_err());
        // A device that did not select the project cannot run the visual.
        let narrowed = DeviceContext {
            projects: Some(vec!["other".into()]),
            ..web_device("tab-narrowed", Permission::Read)
        };
        assert_eq!(
            tap(&window, cx, &narrowed, ok(json!(1))),
            Err(policy::Code::NotSelected.failure())
        );
        let selected = DeviceContext {
            projects: Some(vec![own]),
            ..web_device("tab-selected", Permission::Read)
        };
        assert!(tap(&window, cx, &selected, ok(json!(1))).is_ok());
        // A flood: the burst gets through, then the device is told to slow down while another device is not.
        let flood = web_device("tab-flood", Permission::Read);
        let answers: Vec<_> = (0..60)
            .map(|_| tap(&window, cx, &flood, ok(json!(1))))
            .collect();
        assert!(
            answers[..3].iter().all(Result::is_ok),
            "the first taps pass"
        );
        assert!(
            answers
                .iter()
                .any(|a| *a == Err(policy::Code::Busy.failure())),
            "a device over its rate is refused"
        );
        assert!(
            tap(
                &window,
                cx,
                &web_device("tab-calm", Permission::Read),
                ok(json!(1))
            )
            .is_ok()
        );
    }

    #[gpui::test]
    fn a_monos_own_sessions_follow_the_monos_selection(cx: &mut gpui::TestAppContext) {
        let (window, id, other) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                let monos = shell.monos.clone().unwrap();
                let (chat_mono, habit_mono) = monos.update(cx, |monos, _| {
                    let chat = monos.roster.create(Vec::new()).id.clone();
                    monos.roster.get_mut(&chat).unwrap().session_id = Some(id);
                    let habit = monos.roster.create(Vec::new()).id.clone();
                    monos
                        .roster
                        .get_mut(&habit)
                        .unwrap()
                        .habit_sessions
                        .push(other);
                    (chat, habit)
                });
                let denied = Some(policy::Code::NotSelected.failure());
                for (session, owner) in [(id, &chat_mono), (other, &habit_mono)] {
                    let conversation = shell.mobile_session_id(session);
                    // Selecting only some other Mono hides this Mono's session.
                    let narrowed = web(None, Some(vec!["other".into()]));
                    assert_eq!(
                        shell.mobile_target(&conversation, &narrowed, cx).err(),
                        denied
                    );
                    assert_eq!(
                        shell
                            .mobile_target(&conversation, &web(None, Some(vec![])), cx)
                            .err(),
                        denied
                    );
                    // The owner selected, no selection, and a phone all still reach it.
                    for device in [
                        web(None, Some(vec![owner.clone()])),
                        web(None, None),
                        phone(),
                    ] {
                        assert!(matches!(
                            shell.mobile_target(&conversation, &device, cx),
                            Ok(Target::Session(found)) if found == session
                        ));
                    }
                }
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_remote_mono_edit_cannot_reach_beyond_a_monos_look_and_projects(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                let forbidden = Some(Err(policy::Code::Forbidden.failure()));
                let device = web(None, None);
                // Fields that are not the Mono's look, model or project list.
                for params in [
                    json!({"monoId": "m1", "addPath": "/etc"}),
                    json!({"monoId": "m1", "removePaths": ["/x"]}),
                    json!({"monoId": "m1", "habits": [{"name": "h"}]}),
                    json!({"monoId": "m1", "runtimeMode": "full-access"}),
                    json!({"monoId": "m1", "terminals": [{"command": "ls"}]}),
                    json!({"monoId": "m1", "subsessions": {"model": "m", "access": "full-access"}}),
                    // The browser, its trust and origins, access, paths and soul stay on the computer.
                    json!({"monoId": "m1", "browser": {"enabled": true, "trust": "full-auto"}}),
                    json!({"monoId": "m1", "browserTrust": "full-auto"}),
                    json!({"monoId": "m1", "allowedOrigins": ["https://a.example"]}),
                    json!({"monoId": "m1", "blockedOrigins": []}),
                    json!({"monoId": "m1", "access": "full-access"}),
                    json!({"monoId": "m1", "paths": ["/"]}),
                    json!({"monoId": "m1", "workflows": []}),
                    json!({"monoId": "m1", "soul": "x"}),
                    json!({"monoId": "m1", "peerInbox": []}),
                    json!({"monoId": "m1", "acceptPeerCommands": true}),
                    json!({"monoId": "m1", "heartbeat_minutes": 15}),
                    json!({"monoId": "m1", "heartbeatMinutes": 60, "browser": {}}),
                ] {
                    assert_eq!(
                        ask(shell, window, cx, &device, "mono.update", params.clone()),
                        forbidden,
                        "{params}"
                    );
                }
                assert_eq!(
                    ask(shell, window, cx, &device, "mono.create", json!({"habits": []})),
                    forbidden
                );
                // The fields the phone sends pass this check (and fail later,
                // as this Mono does not exist).
                for params in [
                    json!({"monoId": "m1", "name": "n", "mascot": "x", "color": "#112233"}),
                    json!({"monoId": "m1", "subsessions": {"harness": "claude", "model": "m", "effort": "high"}}),
                    json!({"monoId": "m1", "subsessions": {"harness": "claude", "account": "account-1"}}),
                    json!({"monoId": "m1", "subsessions": {"account": null}}),
                    json!({"monoId": "m1", "heartbeatMinutes": 0}),
                    json!({"monoId": "m1", "heartbeatMinutes": 15, "acceptPeerMessages": false}),
                    json!({"monoId": "m1", "heartbeatMinutes": 120}),
                    json!({"monoId": "m1", "acceptPeerMessages": true}),
                ] {
                    assert!(check_mono_fields("mono.update", &params).is_ok(), "{params}");
                }
                // A value the desktop's own settings do not offer, or the wrong type, is refused.
                for params in [
                    json!({"monoId": "m1", "heartbeatMinutes": 1}),
                    json!({"monoId": "m1", "heartbeatMinutes": 45}),
                    json!({"monoId": "m1", "heartbeatMinutes": 121}),
                    json!({"monoId": "m1", "heartbeatMinutes": -30}),
                    json!({"monoId": "m1", "heartbeatMinutes": 30.5}),
                    json!({"monoId": "m1", "heartbeatMinutes": "30"}),
                    json!({"monoId": "m1", "heartbeatMinutes": null}),
                    json!({"monoId": "m1", "heartbeatMinutes": 4294967326u64}),
                    json!({"monoId": "m1", "acceptPeerMessages": "yes"}),
                    json!({"monoId": "m1", "acceptPeerMessages": 1}),
                    json!({"monoId": "m1", "acceptPeerMessages": null}),
                    json!({"monoId": "m1", "subsessions": {"account": ""}}),
                    json!({"monoId": "m1", "subsessions": {"account": 7}}),
                    json!({"monoId": "m1", "subsessions": {"account": "a b"}}),
                    json!({"monoId": "m1", "subsessions": {"account": "x".repeat(129)}}),
                ] {
                    assert_eq!(
                        check_mono_fields("mono.update", &params).err(),
                        Some(Failure::from("Invalid mobile parameters")),
                        "{params}"
                    );
                }
                assert!(check_mono_fields("mono.create", &json!({})).is_ok());
                assert!(check_mono_fields("mono.create", &Value::Null).is_ok());
                // A device narrowed to p1 cannot remove or add the unselected p2.
                let narrowed = web(Some(vec!["p1".into()]), None);
                for params in [
                    json!({"monoId": "m1", "removeProject": "p2"}),
                    json!({"monoId": "m1", "addProject": "p2"}),
                ] {
                    assert_eq!(
                        ask(shell, window, cx, &narrowed, "mono.update", params),
                        Some(Err(policy::Code::NotSelected.failure()))
                    );
                }
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_remote_edit_sets_the_heartbeat_and_the_peer_switch_and_audits_it(
        cx: &mut gpui::TestAppContext,
    ) {
        let log = std::env::temp_dir().join(format!(
            "monoptah-mono-setting-audit-{}",
            std::process::id()
        ));
        let _turn = audit::test_log(&log);
        let (window, _, _) = super::super::tests::window(cx);
        let (id, _) = new_mono(&window, cx);
        let read = |window: &gpui::WindowHandle<Shell>, cx: &mut gpui::TestAppContext| {
            window
                .update(cx, |shell, _, cx| {
                    let mono = shell
                        .monos
                        .clone()
                        .unwrap()
                        .read(cx)
                        .roster
                        .get(&id)
                        .cloned()
                        .unwrap();
                    (
                        mono.heartbeat_minutes,
                        mono.accept_peer_messages,
                        mono.browser.clone(),
                    )
                })
                .unwrap()
        };
        let before = read(&window, cx);
        assert!(
            before.0 == 0 && before.1,
            "defaults: heartbeat off, peer messages on"
        );
        let update = |params: Value, cx: &mut gpui::TestAppContext| {
            let params = params.as_object().cloned().map(|mut m| {
                m.insert("monoId".into(), json!(id));
                Value::Object(m)
            });
            window
                .update(cx, |shell, window, cx| {
                    ask(
                        shell,
                        window,
                        cx,
                        &web(None, None),
                        "mono.update",
                        params.unwrap(),
                    )
                })
                .unwrap()
        };
        assert_eq!(
            update(json!({"heartbeatMinutes": 60}), cx),
            Some(Ok(Value::Null))
        );
        assert_eq!(read(&window, cx).0, 60);
        assert_eq!(
            update(json!({"heartbeatMinutes": 0}), cx),
            Some(Ok(Value::Null))
        );
        assert_eq!(read(&window, cx).0, 0, "zero turns heartbeats off");
        assert_eq!(
            update(
                json!({"heartbeatMinutes": 15, "acceptPeerMessages": false}),
                cx
            ),
            Some(Ok(Value::Null))
        );
        let after = read(&window, cx);
        assert_eq!((after.0, after.1), (15, false));
        // Refused values change nothing, not even the other field of the same call.
        for params in [
            json!({"heartbeatMinutes": 7, "acceptPeerMessages": true}),
            json!({"heartbeatMinutes": 30, "acceptPeerMessages": "true"}),
        ] {
            assert!(matches!(update(params, cx), Some(Err(_))));
            let now = read(&window, cx);
            assert_eq!((now.0, now.1), (15, false));
        }
        // The browser is untouched by any of it.
        assert_eq!(read(&window, cx).2, before.2);
        // Each accepted change wrote a line naming the setting and value, and nothing else.
        let lines: Vec<Value> = audit::read_recent(&log, 50)
            .into_iter()
            .filter(|line| line["event"] == "mono_setting_change")
            .collect();
        let details: Vec<&str> = lines.iter().filter_map(|l| l["detail"].as_str()).collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(
            details.contains(&format!("mono={id} heartbeatMinutes=60").as_str()),
            "{details:?}"
        );
        assert!(
            details.contains(&format!("mono={id} heartbeatMinutes=0").as_str()),
            "{details:?}"
        );
        assert!(
            details.contains(
                &format!("mono={id} heartbeatMinutes=15 acceptPeerMessages=false").as_str()
            ),
            "{details:?}"
        );
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
    }

    #[gpui::test]
    fn a_remote_edit_refuses_an_account_the_desktop_does_not_list(cx: &mut gpui::TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let (id, _) = new_mono(&window, cx);
        let answer = window
            .update(cx, |shell, window, cx| {
                ask(
                    shell,
                    window,
                    cx,
                    &web(None, None),
                    "mono.update",
                    json!({"monoId": id, "subsessions": {"harness": "claude", "account": "account-nobody-made"}}),
                )
            })
            .unwrap();
        assert_eq!(answer, Some(Err(Failure::from("Unknown account"))));
        let kept = window
            .update(cx, |shell, _, cx| {
                shell
                    .monos
                    .clone()
                    .unwrap()
                    .read(cx)
                    .roster
                    .get(&id)
                    .unwrap()
                    .subsessions
                    .clone()
            })
            .unwrap();
        assert_eq!(kept, None, "nothing was written");
    }

    #[gpui::test]
    fn a_remote_edit_refuses_an_account_of_another_provider(cx: &mut gpui::TestAppContext) {
        use monocode_core::provider::Kind;
        let (window, _, _) = super::super::tests::window(cx);
        let (id, _) = new_mono(&window, cx);
        let (claude, codex) = cx.update(|cx| {
            if crate::accounts::get(cx).is_none() {
                let store: crate::runtime::Database = std::sync::Arc::new(std::sync::Mutex::new(
                    monocode_core::store::Store::open(std::path::Path::new(":memory:")).unwrap(),
                ));
                crate::accounts::install(store, cx);
            }
            crate::accounts::get(cx).unwrap().update(cx, |center, _| {
                (
                    center.book.add(Kind::Claude, "Work").unwrap().id,
                    center.book.add(Kind::Codex, "Personal").unwrap().id,
                )
            })
        });
        let update = |cx: &mut gpui::TestAppContext, subsessions: Value| {
            window
                .update(cx, |shell, window, cx| {
                    ask(
                        shell,
                        window,
                        cx,
                        &web(None, None),
                        "mono.update",
                        json!({"monoId": id, "subsessions": subsessions}),
                    )
                })
                .unwrap()
        };
        assert_eq!(
            update(cx, json!({"harness": "claude", "account": codex})),
            Some(Err(Failure::from(
                "That is a Codex account; choose a Claude Code account"
            )))
        );
        let kept = |cx: &mut gpui::TestAppContext| {
            window
                .update(cx, |shell, _, cx| {
                    let monos = shell.monos.clone().unwrap();
                    monos.read(cx).roster.get(&id).unwrap().subsessions.clone()
                })
                .unwrap()
        };
        assert_eq!(kept(cx), None, "nothing was written");
        assert_eq!(
            update(cx, json!({"harness": "claude", "account": claude})),
            Some(Ok(Value::Null))
        );
        assert_eq!(kept(cx).and_then(|s| s.account), Some(claude));
    }

    #[gpui::test]
    fn the_mono_profile_reports_the_new_settings_and_a_browser_that_names_no_path_or_id(
        cx: &mut gpui::TestAppContext,
    ) {
        use monocode_core::mono::browser::{BrowserLevel, MonoBrowser};
        let (window, _, _) = super::super::tests::window(cx);
        let (id, _) = new_mono(&window, cx);
        window
            .update(cx, |shell, _, cx| {
                shell.monos.clone().unwrap().update(cx, |monos, _| {
                    let mono = monos.roster.get_mut(&id).unwrap();
                    mono.heartbeat_minutes = 120;
                    mono.accept_peer_messages = false;
                    mono.browser = Some(MonoBrowser {
                        enabled: true,
                        ardia_profile: "p-private-id-1".into(),
                        ardia_profile_name: "Work".into(),
                        ardia_profiles: Vec::new(),
                        blocked_origins: vec!["https://bank.example".into()],
                        allowed_origins: vec![],
                        trusted_origins: vec![],
                        trust: BrowserLevel::ReadOnly,
                        site: Default::default(),
                    });
                });
            })
            .unwrap();
        let (request, mut answer) = Request::with_receiver(
            "c-profile",
            "mono.profile",
            json!({"monoId": id}),
            web(None, None),
        );
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        let profile = answer.try_recv().expect("answered").expect("a profile");
        assert_eq!(profile["heartbeatMinutes"], 120);
        assert_eq!(profile["heartbeatIntervals"], json!([15, 30, 60, 120]));
        assert_eq!(profile["acceptPeerMessages"], false);
        let browser = &profile["browser"];
        assert_eq!(browser["enabled"], true);
        assert_eq!(browser["profile"], "Work");
        assert_eq!(browser["trust"], "read-only");
        assert_eq!(browser["blockedOrigins"], json!(["https://bank.example"]));
        assert_eq!(browser["allowedCount"], 0);
        assert!(browser["activity"].is_array());
        let text = browser.to_string();
        assert!(!text.contains("p-private-id-1"), "{text}");
        assert!(
            !text.contains("token") && !text.contains("secret"),
            "{text}"
        );
    }

    /// A new Mono of the shell, with its name.
    fn new_mono(
        window: &gpui::WindowHandle<Shell>,
        cx: &mut gpui::TestAppContext,
    ) -> (String, String) {
        let made = window
            .update(cx, |shell, window, cx| {
                let monos = shell.mono_manager();
                monos.update(cx, |m, cx| m.create(Vec::new(), window, cx));
                let mono = monos.read(cx).current().unwrap().clone();
                (mono.id.clone(), mono.label())
            })
            .unwrap();
        cx.run_until_parked();
        made
    }

    /// Sends `mono.reset` for `id` as `device` and returns what the app answered once it settled.
    fn reset_mono(
        window: &gpui::WindowHandle<Shell>,
        cx: &mut gpui::TestAppContext,
        device: &DeviceContext,
        params: Value,
    ) -> Option<Result<Value, Failure>> {
        let command = format!("c-reset-{}", params);
        let (request, mut answer) =
            Request::with_receiver(&command, "mono.reset", params, device.clone());
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        answer.try_recv().ok()
    }

    #[gpui::test]
    fn a_web_mono_reset_tells_the_person_at_the_computer_and_a_phone_does_not(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let (id, name) = new_mono(&window, cx);
        let notices = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                cx.default_global::<super::super::remote_update::State>()
                    .notices
                    .clone()
            })
        };
        let before = notices(cx).len();
        // A phone resets silently, as before.
        let answer = reset_mono(&window, cx, &phone(), json!({"monoId": id}));
        assert_eq!(answer, Some(Ok(Value::Null)));
        assert_eq!(notices(cx).len(), before, "a phone raises no banner");
        // A web device is always announced, by its name and the Mono's.
        let answer = reset_mono(
            &window,
            cx,
            &web(None, None),
            json!({"monoId": id, "deleteFiles": false}),
        );
        assert_eq!(answer, Some(Ok(Value::Null)));
        let all = notices(cx);
        assert_eq!(all.len(), before + 1);
        assert_eq!(
            all.last().unwrap(),
            &format!("A remote device reset {name}'s conversation.")
        );
        // A failed reset announces nothing.
        let answer = reset_mono(&window, cx, &web(None, None), json!({"monoId": "gone"}));
        assert!(matches!(answer, Some(Err(_))));
        assert_eq!(notices(cx).len(), before + 1);
    }

    #[gpui::test]
    fn a_remote_mono_delete_needs_the_hosts_word_and_deletes_only_that_mono(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let (id, name) = new_mono(&window, cx);
        let (kept, _) = new_mono(&window, cx);
        let mut turn = 0;
        let mut delete = |cx: &mut gpui::TestAppContext, params: Value| {
            turn += 1;
            let command = format!("c-delete-{turn}");
            let (request, mut answer) =
                Request::with_receiver(&command, "mono.delete", params, web(None, None));
            window
                .update(cx, |shell, window, cx| {
                    shell.handle_mobile_request(request, window, cx)
                })
                .unwrap();
            cx.run_until_parked();
            answer.try_recv().expect("answered")
        };
        let roster = |cx: &mut gpui::TestAppContext| -> Vec<String> {
            window
                .update(cx, |shell, _, cx| {
                    let monos = shell.monos.clone().unwrap();
                    let monos = monos.read(cx);
                    monos.roster.monos.iter().map(|m| m.id.clone()).collect()
                })
                .unwrap()
        };
        let notices = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                cx.default_global::<super::super::remote_update::State>()
                    .notices
                    .clone()
            })
        };
        let log = std::env::temp_dir().join(format!("zptah-delete-audit-{id}"));
        let _turn = audit::test_log(&log);
        let recorded = || {
            audit::read_recent(&log, 100)
                .into_iter()
                .filter(|line| line["event"] == "mono_deleted")
                .map(|line| (line["detail"].clone(), line["fingerprint"].clone()))
                .collect::<Vec<_>>()
        };
        let (host, dir) = web_host(&window, cx);
        let (all, before) = (roster(cx), notices(cx).len());
        // A request the host did not mark is refused, whatever ticket it carries.
        for params in [
            json!({"monoId": id}),
            json!({"monoId": id, "ticket": "fake-ticket"}),
        ] {
            let failure = delete(cx, params).unwrap_err();
            assert_eq!(failure.code.as_deref(), Some("fresh_required"));
        }
        // The Chief is not a Mono of the roster: it is never deleted, nor is an unknown one.
        for other in [policy::CHIEF_CONVERSATION, "gone", ""] {
            assert!(delete(cx, json!({"monoId": other, "ticketVerified": true})).is_err());
        }
        // Nor is one whose caller was already told the desktop did not answer.
        let (request, answer) = Request::with_receiver(
            "c-late",
            "mono.delete",
            json!({"monoId": id, "ticketVerified": true}),
            web(None, None),
        );
        drop(answer);
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        // Nor one that is being reset, as on the desktop.
        let resetting = |on: bool, cx: &mut gpui::TestAppContext| {
            window
                .update(cx, |shell, _, cx| {
                    shell.monos.clone().unwrap().update(cx, |monos, _| {
                        if on {
                            monos.phone_resets.insert(id.clone());
                        } else {
                            monos.phone_resets.remove(&id);
                        }
                    })
                })
                .unwrap()
        };
        resetting(true, cx);
        assert_eq!(
            delete(cx, json!({"monoId": id, "ticketVerified": true})),
            Err(Failure::from(
                "This Mono is being reset. Try again in a moment."
            ))
        );
        resetting(false, cx);
        assert_eq!(roster(cx), all);
        assert_eq!(notices(cx).len(), before, "a refusal announces nothing");
        assert!(recorded().is_empty());
        // The verified call deletes that Mono only, and the person at the computer is told.
        let verified = json!({"monoId": id, "ticketVerified": true});
        assert_eq!(delete(cx, verified.clone()), Ok(Value::Null));
        let left = roster(cx);
        assert!(!left.contains(&id) && left.contains(&kept));
        assert_eq!(left.len(), all.len() - 1);
        assert_eq!(
            notices(cx).last().unwrap(),
            &format!("Test phone deleted {name}.")
        );
        assert!(delete(cx, verified).is_err(), "it is gone");
        assert_eq!(notices(cx).len(), before + 1);
        let line = recorded();
        assert_eq!(line.len(), 1);
        assert_eq!(line[0].0, format!("mono={id}"));
        assert!(
            line[0].1.as_str().is_some_and(|print| !print.is_empty()),
            "the record names the device: {line:?}"
        );
        // A delete that can not be saved is not one: the device hears so, nothing is recorded or
        // announced, and the Mono stays.
        let store = window
            .update(cx, |shell, _, _| shell.store.clone())
            .unwrap();
        let refuse = |on| crate::monos::tests::refuse_roster_writes(&store, on);
        refuse(true);
        let verified = json!({"monoId": kept, "ticketVerified": true});
        let failure = delete(cx, verified).unwrap_err();
        assert!(failure.error.contains("was not deleted"), "{failure:?}");
        refuse(false);
        assert_eq!(roster(cx), left);
        assert_eq!(notices(cx).len(), before + 1);
        assert_eq!(recorded().len(), 1);
        // The call itself ends in an error (the caller is gone by the time it is answered): the
        // finished delete is on record all the same.
        let (request, answer) = Request::with_receiver(
            "c-lost",
            "mono.delete",
            json!({"monoId": kept, "ticketVerified": true}),
            web(None, None),
        );
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        assert_eq!(
            recorded().len(),
            1,
            "nothing is on record before it is saved"
        );
        drop(answer);
        cx.run_until_parked();
        assert!(!roster(cx).contains(&kept));
        assert!(
            recorded()
                .iter()
                .any(|(detail, _)| *detail == format!("mono={kept}"))
        );
        drop(host);
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Gives the shell a host that knows the device of [`web`], with Control and every Mono. It
    /// serves nobody: no link is started. Returns it with its folder.
    fn web_host(
        window: &gpui::WindowHandle<Shell>,
        cx: &mut gpui::TestAppContext,
    ) -> (MobileHost, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("zptah-web-host-{}", monocode_core::mono::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (host, _events) = MobileHost::open(dir.join("mobile-access.json")).unwrap();
        host.set_flags_for_test(false, true);
        host.add_device_for_test(
            serde_json::from_value(json!({
                "id": "web", "name": "Test phone", "fingerprint": "fake-fingerprint",
                "kind": "web", "permission": "control",
            }))
            .unwrap(),
        );
        window
            .update(cx, |shell, _, _| shell.mobile.host = Some(host.clone()))
            .unwrap();
        (host, dir)
    }

    /// A verified delete can wait in the app's queue after the host's last look at the device.
    #[gpui::test]
    fn a_queued_remote_mono_delete_is_refused_when_the_device_changed_while_it_waited(
        cx: &mut gpui::TestAppContext,
    ) {
        use policy::Permission;
        let (window, _, _) = super::super::tests::window(cx);
        let (id, _) = new_mono(&window, cx);
        type Change = fn(&MobileHost, &str);
        let changes: [(&str, Change, &str); 5] = [
            (
                "revoked",
                |host, _| host.web_revoke("web").unwrap(),
                "revoked",
            ),
            (
                "lowered",
                |host, _| {
                    host.set_device_access("web", DeviceKind::Web, Permission::Read, None, None)
                        .unwrap();
                },
                "read_only",
            ),
            (
                "narrowed",
                |host, _| {
                    let monos = Some(vec!["other".to_owned()]);
                    host.set_device_access(
                        "web",
                        DeviceKind::Web,
                        Permission::Control,
                        None,
                        monos,
                    )
                    .unwrap();
                },
                "not_selected",
            ),
            (
                "changed, but it still may",
                |host, id| {
                    let monos = Some(vec![id.to_owned()]);
                    host.set_device_access(
                        "web",
                        DeviceKind::Web,
                        Permission::Control,
                        None,
                        monos,
                    )
                    .unwrap();
                },
                "fresh_required",
            ),
            (
                "web access off",
                |host, _| host.set_flags_for_test(false, false),
                "",
            ),
        ];
        for (what, change, code) in changes {
            let (host, dir) = web_host(&window, cx);
            // Forwarded by the host while the device could still delete.
            let (request, mut answer) = Request::with_receiver(
                &format!("c-{what}"),
                "mono.delete",
                json!({"monoId": id, "ticketVerified": true}),
                web(None, None),
            );
            change(&host, &id);
            window
                .update(cx, |shell, window, cx| {
                    shell.handle_mobile_request(request, window, cx)
                })
                .unwrap();
            cx.run_until_parked();
            let failure = answer.try_recv().expect("answered").expect_err(what);
            assert_eq!(failure.code.as_deref().unwrap_or_default(), code, "{what}");
            let kept = window
                .update(cx, |shell, _, cx| {
                    let monos = shell.monos.clone().unwrap();
                    monos.read(cx).roster.get(&id).is_some()
                })
                .unwrap();
            assert!(kept, "{what}: the Mono is still there");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Asks for the usage of the Claude accounts and returns the answer and how long it took on the
    /// test's clock.
    fn ask_usage(
        window: &gpui::WindowHandle<Shell>,
        cx: &mut gpui::TestAppContext,
        params: Value,
    ) -> (Value, std::time::Duration) {
        let (request, mut answer) =
            Request::with_receiver("c-usage", "accounts.usage", params, web(None, None));
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        let step = std::time::Duration::from_millis(100);
        let mut waited = std::time::Duration::ZERO;
        loop {
            cx.run_until_parked();
            if let Ok(answer) = answer.try_recv() {
                return (answer.expect("usage"), waited);
            }
            cx.executor().advance_clock(step);
            waited += step;
            assert!(waited < REPLY_WAIT, "the host has given up by now");
        }
    }

    #[gpui::test]
    fn a_remote_usage_refresh_asks_for_the_same_check_as_the_button_once_a_minute(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let center = cx.update(|cx| crate::accounts::get(cx).unwrap());
        let keys = cx.update(|cx| {
            center.update(cx, |center, _| {
                ["One", "Two"].map(|label| {
                    let id = center.book.add(Kind::Claude, label).unwrap().id;
                    crate::accounts::Key::new(Kind::Claude, center.profile(&id), None)
                })
            })
        });
        // Whether each account's next fetch may spend a message. A test build starts no fetch, so
        // the mark stays; taking it here is what the fetch would do.
        let marked = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                center.update(cx, |center, _| {
                    keys.each_ref().map(|key| {
                        center
                            .usage
                            .get_mut(key)
                            .is_some_and(|state| std::mem::take(&mut state.manual))
                    })
                })
            })
        };
        // A plain poll never asks for it, however often.
        for params in [
            json!({"provider": "claude"}),
            json!({"provider": "claude", "refresh": false}),
            json!({"provider": "claude", "refresh": "true"}),
        ] {
            ask_usage(&window, cx, params);
            assert_eq!(marked(cx), [false, false]);
        }
        // Refresh does, for every account of the provider, and not again within the minute.
        let refresh = json!({"provider": "claude", "refresh": true});
        ask_usage(&window, cx, refresh.clone());
        assert_eq!(marked(cx), [true, true]);
        for _ in 0..3 {
            ask_usage(&window, cx, refresh.clone());
            assert_eq!(marked(cx), [false, false]);
        }
        // The limit is per account: only the one whose minute has passed is checked again.
        cx.update(|cx| {
            center.update(cx, |center, _| {
                center.usage.get_mut(&keys[0]).unwrap().probed = None;
            })
        });
        ask_usage(&window, cx, refresh);
        assert_eq!(marked(cx), [true, false]);
    }

    #[gpui::test]
    fn a_remote_usage_refresh_waits_for_a_slow_check_and_answers_before_the_host_gives_up(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let center = cx.update(|cx| crate::accounts::get(cx).unwrap());
        let key = cx.update(|cx| {
            center.update(cx, |center, _| {
                let id = center.book.add(Kind::Claude, "Slow").unwrap().id;
                let key = crate::accounts::Key::new(Kind::Claude, center.profile(&id), None);
                center.usage.entry(key.clone()).or_default().fetching = true;
                key
            })
        });
        let secs = std::time::Duration::from_secs;
        // A check that never ends: the last reading is answered, marked stale, in time.
        let (answer, waited) =
            ask_usage(&window, cx, json!({"provider": "claude", "refresh": true}));
        assert!(waited > secs(15) && waited < REPLY_WAIT, "{waited:?}");
        assert_eq!(answer["accounts"][&key.profile.id]["stale"], true);
        // Pressed while a check was in flight, it queued no second one.
        cx.update(|cx| {
            let state = &center.read(cx).usage[&key];
            assert!(!state.manual && !state.queued && state.probed.is_none());
        });
        // A plain poll keeps its shorter wait.
        let (_, waited) = ask_usage(&window, cx, json!({"provider": "claude"}));
        assert!(waited <= secs(11), "{waited:?}");
    }

    /// Sends a `mono.browser*` call as `device` and returns the answer once it settled.
    fn browser_call(
        window: &gpui::WindowHandle<Shell>,
        cx: &mut gpui::TestAppContext,
        device: &DeviceContext,
        method: &str,
        params: Value,
    ) -> Option<Result<Value, Failure>> {
        let command = format!("c-browser-{params}");
        let (request, mut answer) =
            Request::with_receiver(&command, method, params, device.clone());
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        answer.try_recv().ok()
    }

    /// Sends one request under `command` and returns where its answer arrives.
    fn send_command(
        window: &gpui::WindowHandle<Shell>,
        cx: &mut gpui::TestAppContext,
        command: &str,
        method: &str,
        params: Value,
    ) -> impl FnMut(&mut gpui::TestAppContext) -> Option<Result<Value, Failure>> + use<> {
        let (request, mut answer) = Request::with_receiver(command, method, params, phone());
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        move |cx| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(100));
            }
            cx.run_until_parked();
            answer.try_recv().ok()
        }
    }

    #[gpui::test]
    fn a_slow_git_action_answers_pending_before_the_host_gives_up(cx: &mut gpui::TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let params = json!({"projectId": "p", "action": "sync"});
        // A job that never finishes, as a push behind a slow hook looks to the phone.
        window
            .update(cx, |shell, _, _| {
                shell.mobile.git_jobs.insert(
                    "slow".into(),
                    GitJob {
                        signature: params.to_string(),
                        result: Default::default(),
                        progress: Default::default(),
                        failure_heard: false,
                    },
                );
            })
            .unwrap();
        let (request, mut answer) =
            Request::with_receiver("slow", "project.gitAction", params, phone());
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        let step = std::time::Duration::from_millis(100);
        let mut waited = std::time::Duration::ZERO;
        let reply = loop {
            cx.run_until_parked();
            if let Ok(reply) = answer.try_recv() {
                break reply;
            }
            assert!(waited < REPLY_WAIT, "still no answer after {waited:?}");
            cx.executor().advance_clock(step);
            waited += step;
        };
        assert_eq!(reply, Ok(json!({"pending": true})));
        assert!(
            waited + std::time::Duration::from_secs(4) <= REPLY_WAIT,
            "{waited:?}"
        );
    }

    #[gpui::test]
    fn a_failed_git_action_is_heard_once_and_then_retried_without_a_second_commit(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let base = std::env::temp_dir().join(format!(
            "zptah-mobile-git-retry-{}-{}",
            std::process::id(),
            monocode_core::time::now_ms()
        ));
        let repo = base.join("repo");
        let remote = base.join("remote.git");
        std::fs::create_dir_all(&repo).unwrap();
        let git = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        git(&repo, &["init", "-q"]);
        git(&repo, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        git(&repo, &["config", "user.name", "Test"]);
        git(&repo, &["config", "user.email", "t@example.com"]);
        git(&repo, &["config", "commit.gpgsign", "false"]);
        std::fs::write(repo.join("a.txt"), "one\n").unwrap();
        git(&repo, &["add", "a.txt"]);
        git(
            &repo,
            &["remote", "add", "origin", &remote.to_string_lossy()],
        );
        let path = repo.to_string_lossy().into_owned();
        window
            .update(cx, |shell, _, _| {
                shell.workspace.projects.push(path.clone())
            })
            .unwrap();
        let params = json!({"projectId": project_id(&path), "action": "commit", "message": "one", "push": true});

        // The reply of the first attempt is lost, so the error is still owed.
        drop(send_command(
            &window,
            cx,
            "g1",
            "project.gitAction",
            params.clone(),
        ));
        for _ in 0..3 {
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(100));
        }
        cx.run_until_parked();
        let made = git(&repo, &["rev-parse", "HEAD"]);
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "-q", "--bare"]);
        let mut again = send_command(&window, cx, "g1", "project.gitAction", params.clone());
        assert!(
            again(cx).expect("an answer").is_err(),
            "the real error, once"
        );

        // Asked again with the remote fixed: the push runs, the commit does not.
        let mut retried = send_command(&window, cx, "g1", "project.gitAction", params.clone());
        assert_eq!(retried(cx), Some(Ok(json!({}))));
        assert_eq!(git(&repo, &["rev-parse", "HEAD"]), made);
        assert_eq!(git(&remote, &["rev-parse", "main"]), made);

        // A success is kept: the same ID never pushes again.
        std::fs::remove_dir_all(&remote).unwrap();
        let mut repeated = send_command(&window, cx, "g1", "project.gitAction", params);
        assert_eq!(repeated(cx), Some(Ok(json!({}))));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[gpui::test]
    fn a_vault_add_sent_again_gets_the_first_answer(cx: &mut gpui::TestAppContext) {
        const FAKE: &str = "fake-vault-value-123";
        let (window, _, _) = super::super::tests::window(cx);
        let dir = vault_store(&window, cx);
        let params = json!({"name": "Shop", "value": FAKE});

        let first = send_command(&window, cx, "v1", "vault.add", params.clone())(cx)
            .expect("an answer")
            .expect("added");
        let again = send_command(&window, cx, "v1", "vault.add", params)(cx)
            .expect("an answer")
            .expect("the first answer, not a taken name");
        assert_eq!(again, first);
        let other = json!({"name": "Shop", "value": "fake-vault-value-456"});
        let refused = send_command(&window, cx, "v1", "vault.add", other)(cx)
            .expect("an answer")
            .unwrap_err();
        assert!(
            refused.error.contains("different input"),
            "{}",
            refused.error
        );
        window
            .update(cx, |shell, _, _| {
                for receipt in shell.mobile.receipts.values() {
                    let (Receipt::Pending(signature) | Receipt::Done(signature, _)) = receipt;
                    assert!(!signature.contains(FAKE));
                }
                assert!(!format!("{first}").contains(FAKE));
            })
            .unwrap();

        // A failed command leaves no place behind, a vault add or any other.
        let failed =
            send_command(&window, cx, "s1", "session.rename", json!({}))(cx).expect("an answer");
        assert!(failed.is_err());
        // A failed add is not kept: the same ID may try again.
        let empty = json!({"name": "", "value": FAKE});
        for _ in 0..2 {
            let failed = send_command(&window, cx, "v2", "vault.add", empty.clone())(cx)
                .expect("an answer")
                .unwrap_err();
            assert!(!failed.error.contains("still working"), "{}", failed.error);
        }
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.mobile.receipt_order, ["v1"]);
                assert_eq!(shell.mobile.receipts.len(), 1);
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[gpui::test]
    fn a_pending_git_action_that_fails_is_answered_with_its_error(cx: &mut gpui::TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let params = json!({"projectId": "p", "action": "sync"});
        let slot: Arc<Mutex<Option<Result<Value, Failure>>>> = Default::default();
        window
            .update(cx, |shell, _, _| {
                shell.mobile.git_jobs.insert(
                    "slow".into(),
                    GitJob {
                        signature: params.to_string(),
                        result: slot.clone(),
                        progress: Default::default(),
                        failure_heard: false,
                    },
                );
            })
            .unwrap();
        let mut first = send_command(&window, cx, "slow", "project.gitAction", params.clone());
        cx.run_until_parked();
        cx.executor().advance_clock(GIT_ACTION_WAIT);
        assert_eq!(first(cx), Some(Ok(json!({"pending": true}))));
        *slot.lock().unwrap() = Some(Err("the hook failed".into()));
        let mut again = send_command(&window, cx, "slow", "project.gitAction", params);
        assert_eq!(again(cx), Some(Err("the hook failed".into())));
        window
            .update(cx, |shell, _, _| {
                assert!(shell.mobile.git_jobs["slow"].failure_heard)
            })
            .unwrap();
    }

    /// The host puts the device in front of each command ID, so two devices that pick the same ID
    /// never share a receipt.
    #[gpui::test]
    fn a_vault_add_from_two_devices_keeps_two_receipts(cx: &mut gpui::TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let dir = vault_store(&window, cx);
        let add = |name: &str| json!({"name": name, "value": "fake-vault-value-123"});
        let first = send_command(&window, cx, "phone:v1", "vault.add", add("Shop"))(cx)
            .expect("an answer")
            .expect("added");
        let other = send_command(&window, cx, "web:v1", "vault.add", add("Bank"))(cx)
            .expect("an answer")
            .expect("added");
        assert_ne!(first, other);
        // The same name from the second device is taken, not the first device's answer.
        let taken =
            send_command(&window, cx, "web:v2", "vault.add", add("Shop"))(cx).expect("an answer");
        assert!(taken.is_err());
        let again =
            send_command(&window, cx, "phone:v1", "vault.add", add("Shop"))(cx).expect("an answer");
        assert_eq!(again, Ok(first));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A change of an entry whose answer was lost: the repeat gets that answer, and the receipt
    /// never holds the value.
    #[gpui::test]
    fn a_repeated_vault_update_or_remove_gets_the_first_answer(cx: &mut gpui::TestAppContext) {
        const FAKE: &str = "fake-vault-value-456";
        let (window, _, _) = super::super::tests::window(cx);
        let dir = vault_store(&window, cx);
        let web = web(None, None);
        let send = |cx: &mut gpui::TestAppContext, id: &str, method: &str, params: Value| {
            let (request, mut answer) = Request::with_receiver(id, method, params, web.clone());
            window
                .update(cx, |shell, window, cx| {
                    shell.handle_mobile_request(request, window, cx)
                })
                .unwrap();
            cx.run_until_parked();
            answer.try_recv().expect("answered")
        };
        let add = json!({"name": "Shop", "value": "fake-vault-value-123"});
        send(cx, "web:1", "vault.add", add).unwrap();
        let update = json!({"name": "Shop", "newName": "Store", "value": FAKE,
            "ticketVerified": true});
        let first = send(cx, "web:2", "vault.update", update.clone()).unwrap();
        // Run again it would not find "Shop".
        assert_eq!(send(cx, "web:2", "vault.update", update.clone()), Ok(first));
        // The repeat needs its own ticket, and another value is another change.
        let mut bare = update.clone();
        bare.as_object_mut().unwrap().remove("ticketVerified");
        let refused = send(cx, "web:2", "vault.update", bare).unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("fresh_required"));
        let mut other = update;
        other["value"] = json!("fake-vault-value-789");
        assert!(send(cx, "web:2", "vault.update", other).is_err());
        let remove = json!({"name": "Store", "ticketVerified": true});
        let first = send(cx, "web:3", "vault.remove", remove.clone()).unwrap();
        assert_eq!(send(cx, "web:3", "vault.remove", remove), Ok(first));
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.mobile.receipts.len(), 3);
                for receipt in shell.mobile.receipts.values() {
                    let (Receipt::Pending(kept) | Receipt::Done(kept, _)) = receipt;
                    assert!(!kept.contains("fake-vault-value"), "{kept}");
                }
                // A change that still runs says so with a code.
                let params = json!({"name": "Bank", "value": FAKE});
                let mut answers = Vec::new();
                for _ in 0..2 {
                    let (request, answer) =
                        Request::with_receiver("web:4", "vault.add", params.clone(), web.clone());
                    answers.push(answer);
                    shell.mobile_vault(request, cx);
                }
                let again = answers[1]
                    .try_recv()
                    .expect("answered at once")
                    .unwrap_err();
                assert_eq!(again.code.as_deref(), Some("in_progress"));
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Gives the test window a store on disk, so the vault has a database and a key.
    fn vault_store(window: &gpui::WindowHandle<Shell>, cx: &mut gpui::TestAppContext) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "zptah-mobile-vault-{}-{}",
            std::process::id(),
            monocode_core::time::now_ms()
        ));
        let store = monocode_core::store::Store::open(&dir.join("store.db")).unwrap();
        window
            .update(cx, |shell, _, _| shell.store = Arc::new(Mutex::new(store)))
            .unwrap();
        dir
    }

    #[gpui::test]
    fn remote_vault_calls_need_control_and_a_reveal_or_re_point_needs_a_web_passkey_ticket(
        cx: &mut gpui::TestAppContext,
    ) {
        const FAKE: &str = "fake-vault-value-123";
        const NEW_FAKE: &str = "fake-vault-value-456";
        let (window, _, _) = super::super::tests::window(cx);
        let dir = vault_store(&window, cx);
        let code = |answer: Option<Result<Value, Failure>>| {
            answer
                .expect("answered")
                .err()
                .and_then(|failure| failure.code)
        };
        let mut reader = web(None, None);
        reader.permission = Permission::Read;
        // A device without Control can neither change nor read the vault.
        for (method, params) in [
            ("vault.list", json!({})),
            ("vault.add", json!({"name": "Shop", "value": FAKE})),
            ("vault.update", json!({"name": "Shop", "note": "x"})),
            ("vault.remove", json!({"name": "Shop"})),
            (
                "vault.reveal",
                json!({"name": "Shop", "ticketVerified": true}),
            ),
        ] {
            let answer = browser_call(&window, cx, &reader, method, params);
            assert_eq!(code(answer).as_deref(), Some("read_only"), "{method}");
        }
        // Add: the answer is metadata only.
        let answer = browser_call(
            &window,
            cx,
            &web(None, None),
            "vault.add",
            json!({"name": "Shop", "value": FAKE, "origin": "https://shop.example",
                   "username": "me@example.test", "note": "test entry"}),
        );
        let added = answer.expect("answered").expect("added");
        assert_eq!(added["added"]["name"], "Shop");
        assert_eq!(added["added"]["origin"], "https://shop.example");
        assert!(!added.to_string().contains(FAKE), "{added}");
        // A phone with Control may add too.
        let answer = browser_call(
            &window,
            cx,
            &phone(),
            "vault.add",
            json!({"name": "Bank", "value": FAKE}),
        );
        assert!(answer.expect("answered").is_ok());
        // List: names, never a value.
        let answer = browser_call(&window, cx, &web(None, None), "vault.list", json!({}));
        let listed = answer.expect("answered").expect("listed");
        let names: Vec<_> = listed["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["Bank", "Shop"]);
        assert!(!listed.to_string().contains(FAKE), "{listed}");
        let notices = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                cx.default_global::<super::super::remote_update::State>()
                    .notices
                    .clone()
            })
        };
        // A rename or a note needs no ticket, and the computer is told.
        let before = notices(cx).len();
        let answer = browser_call(
            &window,
            cx,
            &phone(),
            "vault.update",
            json!({"name": "Shop", "newName": "Store"}),
        );
        let updated = answer.expect("answered").expect("renamed");
        assert_eq!(updated["updated"]["name"], "Store");
        let all = notices(cx);
        assert_eq!(all.len(), before + 1);
        assert!(
            all.last()
                .unwrap()
                .contains("changed the vault entry Store")
        );
        // A new site or value, or a removal, needs a web device with a verified ticket: a phone
        // is refused even if the call claims one, a web device without one too.
        for (method, params) in [
            (
                "vault.update",
                json!({"name": "Store", "origin": "https://attacker.example"}),
            ),
            ("vault.update", json!({"name": "Store", "value": NEW_FAKE})),
            ("vault.remove", json!({"name": "Store"})),
        ] {
            let mut claimed = params.clone();
            claimed["ticketVerified"] = json!(true);
            let answer = browser_call(&window, cx, &phone(), method, claimed);
            assert_eq!(code(answer).as_deref(), Some("forbidden"), "{params}");
            let answer = browser_call(&window, cx, &web(None, None), method, params.clone());
            assert_eq!(code(answer).as_deref(), Some("fresh_required"), "{params}");
        }
        let answer = browser_call(&window, cx, &web(None, None), "vault.list", json!({}));
        let listed = answer.expect("answered").expect("listed");
        assert!(
            listed.to_string().contains("https://shop.example"),
            "{listed}"
        );
        assert!(!listed.to_string().contains("attacker.example"), "{listed}");
        // With the host's verified ticket: a new value; the answer still has no value.
        let answer = browser_call(
            &window,
            cx,
            &web(None, None),
            "vault.update",
            json!({"name": "Store", "value": NEW_FAKE, "ticketVerified": true}),
        );
        let updated = answer.expect("answered").expect("updated");
        assert_eq!(updated["updated"]["name"], "Store");
        assert!(!updated.to_string().contains(NEW_FAKE), "{updated}");
        // Reveal: a phone has no passkey, refused even if the call claims a verified ticket.
        let verified = json!({"name": "Store", "ticketVerified": true});
        let answer = browser_call(&window, cx, &phone(), "vault.reveal", verified.clone());
        assert_eq!(code(answer).as_deref(), Some("forbidden"));
        // A web device without a verified ticket: refused.
        let answer = browser_call(
            &window,
            cx,
            &web(None, None),
            "vault.reveal",
            json!({"name": "Store"}),
        );
        let refused = answer.expect("answered").unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("fresh_required"));
        assert!(!format!("{refused:?}").contains(NEW_FAKE));
        // A web device with Control and the host's verified ticket gets the value.
        let before = notices(cx).len();
        let answer = browser_call(&window, cx, &web(None, None), "vault.reveal", verified);
        let revealed = answer.expect("answered").expect("revealed");
        assert_eq!(revealed, json!({"value": NEW_FAKE}));
        let all = notices(cx);
        assert_eq!(all.len(), before + 1);
        assert!(all.last().unwrap().contains("Store"));
        assert!(!all.last().unwrap().contains(NEW_FAKE));
        // Remove.
        let answer = browser_call(
            &window,
            cx,
            &web(None, None),
            "vault.remove",
            json!({"name": "Store", "ticketVerified": true}),
        );
        let removed = answer.expect("answered").expect("removed");
        assert_eq!(removed["removed"]["name"], "Store");
        let answer = browser_call(&window, cx, &web(None, None), "vault.list", json!({}));
        let listed = answer.expect("answered").expect("listed");
        assert_eq!(listed["entries"].as_array().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[gpui::test]
    fn a_remote_browser_raise_needs_a_ticket_and_every_change_is_announced(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let (id, name) = new_mono(&window, cx);
        let notices = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                cx.default_global::<super::super::remote_update::State>()
                    .notices
                    .clone()
            })
        };
        let start = notices(cx).len();
        let code = |answer: Option<Result<Value, Failure>>| {
            answer
                .expect("answered")
                .err()
                .and_then(|failure| failure.code)
        };
        let raise = json!({"monoId": id, "enabled": true, "ticketVerified": true});
        // No ticket: refused. No desktop setting is involved.
        let answer = browser_call(
            &window,
            cx,
            &web(None, None),
            "mono.browserUpdate",
            json!({"monoId": id, "enabled": true}),
        );
        assert_eq!(code(answer).as_deref(), Some("fresh_required"));
        // A phone can never raise: only the host's web ticket check sets the flag.
        let answer = browser_call(&window, cx, &phone(), "mono.browserUpdate", raise.clone());
        assert_eq!(code(answer).as_deref(), Some("fresh_required"));
        // A device without Control, or one whose selection leaves the Mono out.
        let mut reader = web(None, None);
        reader.permission = Permission::Read;
        let answer = browser_call(&window, cx, &reader, "mono.browserUpdate", raise.clone());
        assert_eq!(code(answer).as_deref(), Some("read_only"));
        let answer = browser_call(
            &window,
            cx,
            &web(None, Some(vec!["other".into()])),
            "mono.browserUpdate",
            raise.clone(),
        );
        assert_eq!(code(answer).as_deref(), Some("not_selected"));
        assert_eq!(
            notices(cx).len(),
            start,
            "nothing changed, nothing announced"
        );
        // A verified ticket: applied and announced.
        let answer = browser_call(&window, cx, &web(None, None), "mono.browserUpdate", raise);
        let reply = answer.expect("answered").expect("applied");
        assert_eq!(reply["setting"]["enabled"], true);
        assert_eq!(
            notices(cx).last().unwrap(),
            &format!("Browser for {name} changed from A remote device: on.")
        );
        // Lowering needs only Control.
        let answer = browser_call(
            &window,
            cx,
            &web(None, None),
            "mono.browserUpdate",
            json!({"monoId": id, "enabled": false, "addBlocked": ["evil.example"]}),
        );
        let reply = answer.expect("answered").expect("lowered");
        assert_eq!(reply["setting"]["enabled"], false);
        assert_eq!(
            reply["setting"]["blockedOrigins"][0],
            "https://evil.example"
        );
        assert_eq!(notices(cx).len(), start + 2);
        // The settings read carries ids, names and the warning, never a path.
        let answer = browser_call(
            &window,
            cx,
            &web(None, None),
            "mono.browserSettings",
            json!({"monoId": id}),
        );
        let settings = answer.expect("answered").expect("settings");
        assert_eq!(settings["setupAllowed"], true);
        assert!(
            settings["fullAutoWarning"]
                .as_str()
                .unwrap()
                .contains("prompt injection")
        );
    }

    #[gpui::test]
    fn compact_on_a_mono_chat_from_the_web_saves_the_checkpoint_first(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let (id, _) = new_mono(&window, cx);
        // Everything before the executor runs, while the checkpoint turn is still ahead.
        window
            .update(cx, |shell, window, cx| {
                let mut calls = 0;
                let mut run = |shell: &mut Shell,
                               window: &mut Window,
                               cx: &mut Context<Shell>,
                               device: &DeviceContext,
                               command: &str| {
                    calls += 1;
                    let (request, mut answer) = Request::with_receiver(
                        &format!("compact-{calls}"),
                        "commands.run",
                        json!({"conversationId": format!("mono:{id}"), "command": command}),
                        device.clone(),
                    );
                    shell.handle_mobile_request(request, window, cx);
                    answer.try_recv().ok()
                };
                let phase = |shell: &Shell, cx: &Context<Shell>| {
                    shell.mono_manager().read(cx).compact_phase(&id)
                };
                // A device that may only read, and any other command, are refused.
                let reader = DeviceContext {
                    permission: Permission::Read,
                    ..web(None, None)
                };
                assert_eq!(
                    run(shell, window, cx, &reader, "compact"),
                    Some(Err(policy::Code::ReadOnly.failure()))
                );
                assert!(matches!(
                    run(shell, window, cx, &web(None, None), "plan"),
                    Some(Err(_))
                ));
                assert_eq!(phase(shell, cx), None);
                // Compact starts with the checkpoint, and a second press while it runs is refused.
                assert_eq!(
                    run(shell, window, cx, &web(None, None), "compact"),
                    Some(Ok(json!({"command": "compact"})))
                );
                assert_eq!(phase(shell, cx), Some("checkpoint"));
                assert!(matches!(
                    run(shell, window, cx, &web(None, None), "compact"),
                    Some(Err(_))
                ));
                // The Mono's card tells the phone which step it is at.
                let work = shell.mobile_catalog_work(cx);
                let (catalog, _, _) = cx
                    .foreground_executor()
                    .block_test(work)
                    .expect("the catalog builds");
                let card = catalog["monos"]
                    .as_array()
                    .and_then(|monos| monos.iter().find(|m| m["id"] == id.as_str()))
                    .cloned()
                    .unwrap_or_default();
                assert_eq!(card["compactPhase"], "checkpoint");
            })
            .unwrap();
    }

    #[gpui::test]
    fn full_access_on_a_mono_chat_from_the_web_needs_the_hosts_ticket_and_is_announced(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let (id, name) = new_mono(&window, cx);
        let notices = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                cx.default_global::<super::super::remote_update::State>()
                    .notices
                    .clone()
            })
        };
        let start = notices(cx).len();
        let code = |answer: Option<Result<Value, Failure>>| {
            answer
                .expect("answered")
                .err()
                .and_then(|failure| failure.code)
        };
        let full = |extra: Value| {
            let mut params =
                json!({"conversationId": format!("mono:{id}"), "runtimeMode": "full-access"});
            for (key, value) in extra.as_object().unwrap() {
                params[key] = value.clone();
            }
            params
        };
        let verified = full(json!({"confirmFullAccess": true, "ticketVerified": true}));
        // A phone has no passkey: refused even if the call claims a verified ticket.
        let answer = browser_call(&window, cx, &phone(), "session.configure", verified.clone());
        assert_eq!(code(answer).as_deref(), Some("forbidden"));
        // No verified ticket, or the warning not confirmed: refused.
        let answer = browser_call(
            &window,
            cx,
            &web(None, None),
            "session.configure",
            full(json!({"confirmFullAccess": true})),
        );
        assert_eq!(code(answer).as_deref(), Some("fresh_required"));
        let answer = browser_call(
            &window,
            cx,
            &web(None, None),
            "session.configure",
            full(json!({"ticketVerified": true})),
        );
        assert_eq!(code(answer).as_deref(), Some("forbidden"));
        // A device whose selection leaves the Mono out.
        let answer = browser_call(
            &window,
            cx,
            &web(None, Some(vec!["other".into()])),
            "session.configure",
            verified.clone(),
        );
        assert_eq!(code(answer).as_deref(), Some("not_selected"));
        assert_eq!(
            notices(cx).len(),
            start,
            "nothing changed, nothing announced"
        );
        // A web device with Control, the host's verified ticket and the warning confirmed.
        let answer = browser_call(&window, cx, &web(None, None), "session.configure", verified);
        answer.expect("answered").expect("applied");
        assert_eq!(
            notices(cx).last().unwrap(),
            &format!("{name} was set to Full access from A remote device.")
        );
    }

    #[gpui::test]
    fn the_mono_profile_carries_the_files_a_reset_could_delete(cx: &mut gpui::TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let (id, _) = new_mono(&window, cx);
        let (request, mut answer) = Request::with_receiver(
            "c-profile",
            "mono.profile",
            json!({"monoId": id}),
            web(None, None),
        );
        window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        let profile = answer.try_recv().expect("answered").expect("a profile");
        assert!(profile["status"].is_string());
        let files = &profile["resetFiles"];
        assert!(
            files["label"].as_str().is_some_and(|l| !l.is_empty()),
            "{files}"
        );
        assert!(files["supported"].is_boolean());
    }

    #[gpui::test]
    fn mono_emoji_checks_the_selection_and_the_hash_before_anything_else(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                let hash = "a".repeat(64);
                let params = json!({"monoId": "m1", "hash": hash});
                let narrowed = web(None, Some(vec!["other".into()]));
                assert_eq!(
                    ask(shell, window, cx, &narrowed, "mono.emoji", params.clone()),
                    Some(Err(policy::Code::NotSelected.failure()))
                );
                // The Chief's pictures need a device that may see the Chief, whatever it selected.
                assert_eq!(
                    ask(
                        shell,
                        window,
                        cx,
                        &narrowed,
                        "mono.emoji",
                        json!({"monoId": policy::CHIEF_CONVERSATION, "hash": hash})
                    ),
                    Some(Err(policy::Code::NotSelected.failure()))
                );
                // Anything that is not 64 lowercase hex digits is not a hash of the library.
                for bad in [
                    json!(""),
                    json!("A".repeat(64)),
                    json!("a".repeat(63)),
                    json!("../../etc/passwd"),
                    Value::Null,
                ] {
                    assert_eq!(
                        ask(
                            shell,
                            window,
                            cx,
                            &web(None, None),
                            "mono.emoji",
                            json!({"monoId": "m1", "hash": bad})
                        ),
                        Some(Err(policy::Code::NotFound.failure())),
                        "{bad}"
                    );
                }
            })
            .unwrap();
    }

    #[gpui::test]
    fn mono_file_writes_only_through_save_file_for_a_control_phone(cx: &mut gpui::TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                let write = json!({"monoId": "m1", "file": "soul", "text": "injected"});
                let web_control = web(None, None);
                assert_eq!(
                    ask(shell, window, cx, &web_control, "mono.file", write.clone()),
                    Some(Err(policy::Code::Forbidden.failure()))
                );
                let mut read_only = phone();
                read_only.permission = Permission::Read;
                assert_eq!(
                    ask(shell, window, cx, &read_only, "mono.file", write.clone()),
                    Some(Err(policy::Code::ReadOnly.failure()))
                );
                let hash = json!({"monoId": "m1", "file": "soul", "expectedHash": "h"});
                assert_eq!(
                    ask(shell, window, cx, &web_control, "mono.file", hash),
                    Some(Err(policy::Code::Forbidden.failure()))
                );
                // A control phone is not refused for it (this Mono does not exist).
                let answer = ask(shell, window, cx, &phone(), "mono.file", write);
                assert_ne!(answer, Some(Err(policy::Code::Forbidden.failure())));
                assert_ne!(answer, Some(Err(policy::Code::ReadOnly.failure())));
                // A plain read is not refused for a web device.
                let read = json!({"monoId": "m1", "file": "soul"});
                let answer = ask(shell, window, cx, &web_control, "mono.file", read);
                assert_ne!(answer, Some(Err(policy::Code::Forbidden.failure())));
            })
            .unwrap();
    }

    /// Two Claude accounts in the shell's account book.
    fn claude_accounts(shell: &mut Shell, cx: &mut Context<Shell>) -> (String, String) {
        if crate::accounts::get(cx).is_none() {
            crate::accounts::install(shell.store.clone(), cx);
        }
        crate::accounts::get(cx).unwrap().update(cx, |center, _| {
            let work = center.book.add(Kind::Claude, "Work").unwrap().id;
            let other = center.book.add(Kind::Claude, "Other").unwrap().id;
            (work, other)
        })
    }

    /// The web's account picker sends `providerAccountId` with `switchAccount: true` in
    /// `session.configure`; it is applied like the desktop picker, and a pick that cannot be
    /// applied is an error that changes nothing. Without `switchAccount` the account is the
    /// web's cached one (resent with every change, maybe stale) and is ignored.
    #[gpui::test]
    fn session_configure_switches_the_account_only_on_an_explicit_pick(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, codex, claude) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                let (work, other) = claude_accounts(shell, cx);
                let device = web(None, None);
                let conversation = shell.mobile_session_id(claude);
                let configure =
                    |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>, extra: Value| {
                        let mut params = json!({"conversationId": conversation});
                        params
                            .as_object_mut()
                            .unwrap()
                            .extend(extra.as_object().unwrap().clone());
                        shell.mobile_session_command(&device, "session.configure", &params, window, cx)
                    };
                let account = |shell: &Shell, cx: &App| {
                    shell.sessions[&claude].read(cx).settings.account.id.clone()
                };
                let pick = |id: &str| json!({"providerAccountId": id, "switchAccount": true});

                assert!(configure(shell, window, cx, pick(&work)).is_ok());
                assert_eq!(account(shell, cx), work);
                // The same pick again stays ok.
                assert!(configure(shell, window, cx, pick(&work)).is_ok());
                assert_eq!(account(shell, cx), work);

                // A setting change carrying an outdated account (no `switchAccount`): the setting
                // applies, the request succeeds and the account stays.
                let stale = json!({"providerAccountId": other, "modelSettings": {"thinking": "true"}});
                assert!(configure(shell, window, cx, stale).is_ok());
                assert_eq!(account(shell, cx), work);
                assert_eq!(shell.sessions[&claude].read(cx).settings.thinking, Some(true));
                // Even one naming an account that does not exist is not an error.
                let gone = json!({"providerAccountId": "missing-account", "modelSettings": {"thinking": "false"}});
                assert!(configure(shell, window, cx, gone).is_ok());
                assert_eq!(account(shell, cx), work);

                assert!(configure(shell, window, cx, pick("missing-account")).is_err());
                assert_eq!(account(shell, cx), work);

                // Busy: refused before anything applies, the setting in the same request included.
                shell.sessions[&claude].update(cx, |v, _| v.busy = true);
                let both = json!({"providerAccountId": other, "switchAccount": true, "modelSettings": {"thinking": "true"}});
                assert!(configure(shell, window, cx, both).is_err());
                assert_eq!(account(shell, cx), work);
                assert_eq!(shell.sessions[&claude].read(cx).settings.thinking, Some(false));
                shell.sessions[&claude].update(cx, |v, _| v.busy = false);

                // `default` is the provider's default account.
                assert!(configure(shell, window, cx, pick(monocode_core::accounts::DEFAULT)).is_ok());
                assert_eq!(account(shell, cx), monocode_core::accounts::DEFAULT);

                // A Claude account is not one of a Codex conversation's accounts.
                let codex_id = shell.mobile_session_id(codex);
                let params = json!({"conversationId": codex_id, "providerAccountId": other, "switchAccount": true});
                assert!(
                    shell
                        .mobile_session_command(&device, "session.configure", &params, window, cx)
                        .is_err()
                );
                assert_eq!(
                    shell.sessions[&codex].read(cx).settings.account.id,
                    monocode_core::accounts::DEFAULT
                );
            })
            .unwrap();
    }

    /// A model and an account in one request: the account is checked against the provider the
    /// chat moves to, and is not applied when the move was refused.
    #[gpui::test]
    fn session_configure_applies_a_model_and_an_account_together(cx: &mut gpui::TestAppContext) {
        let (window, codex, _) = super::super::tests::window(cx);
        let work = window
            .update(cx, |shell, window, cx| {
                let (work, _) = claude_accounts(shell, cx);
                let device = web(None, None);
                let params = json!({
                    "conversationId": shell.mobile_session_id(codex),
                    "harness": "claude",
                    "model": "sonnet",
                    "providerAccountId": work,
                    "switchAccount": true,
                    "modelSettings": {"thinking": "true"},
                    "runtimeMode": "auto",
                });
                // A handoff in progress refuses the model pick up front: the chat stays on Codex
                // with its account, settings and access as they were.
                let (thinking, access) = {
                    let v = shell.sessions[&codex].read(cx);
                    (v.settings.thinking, v.settings.access)
                };
                assert_ne!(access, AccessMode::Auto);
                shell.sessions[&codex]
                    .update(cx, |v, _| v.set_status_for_test("Preparing handoff…"));
                assert!(
                    shell
                        .mobile_session_command(&device, "session.configure", &params, window, cx)
                        .is_err()
                );
                let v = shell.sessions[&codex].read(cx);
                assert_eq!(v.summary.provider, Kind::Codex.id());
                assert_eq!(v.settings.account.id, monocode_core::accounts::DEFAULT);
                assert_eq!(v.settings.thinking, thinking);
                assert_eq!(v.settings.access, access);

                shell.sessions[&codex].update(cx, |v, _| v.set_status_for_test(""));
                assert!(
                    shell
                        .mobile_session_command(&device, "session.configure", &params, window, cx)
                        .is_ok()
                );
                work
            })
            .unwrap();
        // The pick lands like the desktop picker's: possibly after the provider move settles.
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                let v = shell.sessions[&codex].read(cx);
                assert_eq!(v.summary.provider, Kind::Claude.id());
                assert_eq!(v.settings.account.id, work);
            })
            .unwrap();
    }

    /// A chat with history moves in place (`switch_account`, which finishes asynchronously).
    #[gpui::test]
    fn session_configure_moves_a_chat_with_history_to_the_picked_account(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, claude) = super::super::tests::window(cx);
        let work = window
            .update(cx, |shell, window, cx| {
                let (work, _) = claude_accounts(shell, cx);
                shell.sessions[&claude].update(cx, |v, _| v.summary.has_messages = true);
                let params = json!({
                    "conversationId": shell.mobile_session_id(claude),
                    "providerAccountId": work,
                    "switchAccount": true,
                });
                assert!(
                    shell
                        .mobile_session_command(
                            &web(None, None),
                            "session.configure",
                            &params,
                            window,
                            cx
                        )
                        .is_ok()
                );
                work
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                let v = shell.sessions[&claude].read(cx);
                assert!(!v.account_switching_for_test());
                assert_eq!(v.settings.account.id, work);
            })
            .unwrap();
    }

    /// A Mono's chat (the web's `MonoEditScreen`) takes the picked account too, and ignores an
    /// account resent without `switchAccount`.
    #[gpui::test]
    fn session_configure_switches_a_monos_account(cx: &mut gpui::TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let (mono, _) = new_mono(&window, cx);
        let work = window
            .update(cx, |shell, window, cx| {
                let (work, other) = claude_accounts(shell, cx);
                let chat = shell
                    .monos
                    .clone()
                    .unwrap()
                    .update(cx, |m, cx| m.mobile_chat(&mono, cx))
                    .unwrap();
                let provider = chat.read(cx).summary.provider.clone();
                if Kind::from_id(&provider) != Kind::Claude {
                    chat.update(cx, |v, cx| {
                        v.mobile_configure(Some((Kind::Claude, None)), &HashMap::new(), None, cx)
                    });
                }
                let device = web(None, None);
                let id = format!("mono:{mono}");
                let stale = json!({"conversationId": id, "providerAccountId": other});
                assert!(
                    shell
                        .mobile_session_command(&device, "session.configure", &stale, window, cx)
                        .is_ok()
                );
                assert_eq!(
                    chat.read(cx).settings.account.id,
                    monocode_core::accounts::DEFAULT
                );
                let pick =
                    json!({"conversationId": id, "providerAccountId": work, "switchAccount": true});
                assert!(
                    shell
                        .mobile_session_command(&device, "session.configure", &pick, window, cx)
                        .is_ok()
                );
                work
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                let chat = shell
                    .monos
                    .clone()
                    .unwrap()
                    .update(cx, |m, cx| m.mobile_chat(&mono, cx))
                    .unwrap();
                assert_eq!(chat.read(cx).settings.account.id, work);
            })
            .unwrap();
    }

    #[gpui::test]
    fn full_access_is_refused_remotely_and_never_a_default(cx: &mut gpui::TestAppContext) {
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                let forbidden = Err(policy::Code::Forbidden.failure());
                let conversation = shell.mobile_session_id(id);
                let params = json!({"conversationId": conversation, "runtimeMode": "full-access"});
                for device in [phone(), web(None, None)] {
                    assert_eq!(
                        shell.mobile_session_command(
                            &device,
                            "session.configure",
                            &params,
                            window,
                            cx
                        ),
                        forbidden
                    );
                }
                assert_eq!(
                    remote_access(&params),
                    Err(policy::Code::Forbidden.failure())
                );
                assert_eq!(
                    remote_access(&json!({"runtimeMode": "auto"})),
                    Ok(Some(AccessMode::Auto))
                );
                assert_eq!(remote_access(&json!({})), Ok(None));
                assert_eq!(remote_access(&json!({"runtimeMode": "bogus"})), Ok(None));
                assert_eq!(
                    remote_default_access(AccessMode::FullAccess),
                    AccessMode::Supervised
                );
                assert_eq!(remote_default_access(AccessMode::Auto), AccessMode::Auto);
                let modes = remote_runtime_modes();
                assert!(!modes.is_empty());
                assert!(modes.iter().all(|m| m["id"] != "full-access"));
                assert!(modes.iter().any(|m| m["id"] == "supervised"));
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_workflow_step_session_is_out_of_the_phone_and_web_catalog(cx: &mut gpui::TestAppContext) {
        let (window, saved, blank) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                shell.sessions[&blank].update(cx, |chat, _| chat.summary.has_messages = true);
                let paths = shell.mobile_projects(cx);
                let ids = |shell: &Shell, cx: &App| {
                    shell
                        .mobile_catalog_sessions(&paths, cx)
                        .into_iter()
                        .map(|entry| entry.id)
                        .collect::<Vec<_>>()
                };
                assert!(ids(shell, cx).contains(&saved));
                shell.workflow_step_started(
                    saved,
                    &saved.to_string(),
                    monocode_core::store::WorkflowStepMark {
                        workflow_id: "wf-aaaaaaaa".into(),
                        run_id: "run-1".into(),
                        node_id: "dev".into(),
                    },
                    cx,
                );
                // The phone and web list never has it; a session that was not marked stays.
                let listed = ids(shell, cx);
                assert!(!listed.contains(&saved), "{listed:?}");
                assert!(listed.contains(&blank), "{listed:?}");
                // The Chief still sees it, as it sees what a Mono started.
                assert!(
                    shell
                        .catalog_sessions(&paths, true, cx)
                        .iter()
                        .any(|entry| entry.id == saved)
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn mobile_catalog_matches_sidebar_visibility_for_saved_and_open_sessions(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, saved, blank) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                let paths = shell.mobile_projects(cx);
                let ids = |shell: &Shell, cx: &App| {
                    shell
                        .mobile_catalog_sessions(&paths, cx)
                        .into_iter()
                        .map(|entry| entry.id)
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    ids(shell, cx),
                    vec![saved],
                    "empty tabs must stay out of the phone's history"
                );
                let view = shell.sessions.remove(&saved).unwrap();
                let entries = shell.mobile_catalog_sessions(&paths, cx);
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].id, saved);
                assert!(
                    entries[0].live.is_none(),
                    "history must not need an open desktop view"
                );
                shell.sessions.insert(saved, view.clone());
                shell.sidebar_hidden_sessions.insert(saved);
                assert!(ids(shell, cx).is_empty());
                shell.sidebar_hidden_sessions.remove(&saved);
                view.update(cx, |chat, _| chat.summary.archived = true);
                assert!(ids(shell, cx).is_empty());
                shell.sessions[&blank].update(cx, |chat, _| chat.summary.has_messages = true);
                assert_eq!(
                    ids(shell, cx),
                    vec![blank],
                    "a real conversation with a default title is still history"
                );
            })
            .unwrap();
    }

    /// The approvals a remote device is shown for `view`, with their opaque ids.
    fn shown(
        view: &Entity<Conversation>,
        cx: &mut Context<Shell>,
    ) -> Vec<crate::conversation::MobileApproval> {
        view.read(cx).mobile_approvals(cx)
    }

    #[gpui::test]
    fn remote_approval_answers_follow_the_flag_and_the_checks(cx: &mut gpui::TestAppContext) {
        use monocode_core::agent::{AccessMode, Decision};
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                let conversation = shell.mobile_session_id(id);
                let view = shell.sessions[&id].clone();
                let ask = |shell: &mut Shell, device: &DeviceContext, params: Value, cx: &mut Context<Shell>| {
                    approvals::dispatch_with(shell, device, "c", &params, true, cx)
                };
                let params = |request: &str, decision: &str| {
                    json!({"conversationId": conversation, "requestId": request, "decision": decision})
                };
                let pending = |cx: &mut Context<Shell>| shown(&view, cx).len();

                // Flag off: the canonical text, and no fields.
                let receive = view.update(cx, |v, _| {
                    v.mobile_test_wait_on(&[("r1", "Run ls", "ls -la")], AccessMode::Supervised)
                });
                let r1 = shown(&view, cx)[0].request_id.clone();
                assert_ne!(r1, "r1", "the id is the desktop's own, not the provider's");
                assert_eq!(
                    approvals::dispatch_with(shell, &phone(), "c", &params(&r1, "allow"), false, cx),
                    Err(policy::Code::Disabled.failure())
                );
                assert_eq!(pending(cx), 1);
                // The gate is on (U-13 passed); the desktop toggle defaults off.
                assert!(!policy::PolicyFlags::default().remote_approvals);
                assert!(!policy::approvals_enabled(), "the toggle defaults off");
                assert!(approvals::read_fields(shell, id, &phone(), cx).is_empty());
                assert!(approvals::frame_fields(shell, id, &phone(), cx).is_empty());

                // A read device is refused by core policy for this method.
                let mut reader = phone();
                reader.permission = Permission::Read;
                assert_eq!(
                    policy::authorize_with(
                        &reader,
                        "session.answerApproval",
                        &params(&r1, "allow"),
                        &policy::PolicyFlags::default(),
                        true
                    )
                    .err()
                    .map(|d| d.code),
                    Some(policy::Code::ReadOnly)
                );

                // Unselected project.
                let narrowed = web(Some(vec!["not-this-project".into()]), None);
                assert_eq!(
                    ask(shell, &narrowed, params(&r1, "allow"), cx),
                    Err(not_selected())
                );
                // Extra keys are forbidden, a bad decision is invalid.
                let forbidden = Err(policy::Code::Forbidden.failure());
                for key in ["scope", "always", "remember", "other"] {
                    let mut extra = params(&r1, "allow");
                    extra[key] = json!(true);
                    assert_eq!(ask(shell, &phone(), extra, cx), forbidden, "{key}");
                }
                for decision in ["session", "always", "ALLOW", ""] {
                    assert_eq!(
                        ask(shell, &phone(), params(&r1, decision), cx),
                        Err("Invalid mobile parameters".into()),
                        "{decision}"
                    );
                }
                assert_eq!(
                    ask(shell, &phone(), json!({"conversationId": conversation, "decision": "allow"}), cx),
                    Err("Invalid mobile parameters".into())
                );
                // A number is not an id, whatever the provider's id looks like.
                let numeric = json!({"conversationId": conversation, "requestId": 1, "decision": "allow"});
                assert_eq!(
                    ask(shell, &phone(), numeric, cx),
                    Err("Invalid mobile parameters".into())
                );
                assert_eq!(pending(cx), 1);
                assert!(receive.try_recv().is_err());

                // A stale or never-shown request is refused, as is the
                // provider's own id: only the desktop's id answers.
                let stale = Err(policy::Code::NotPending.failure());
                assert_eq!(ask(shell, &phone(), params("nope", "allow"), cx), stale);
                assert_eq!(ask(shell, &phone(), params("r1", "allow"), cx), stale);

                // Allow resolves once; a second answer is refused.
                assert_eq!(ask(shell, &phone(), params(&r1, "allow"), cx), Ok(json!({})));
                assert!(matches!(receive.try_recv().unwrap().decision, Decision::Allow));
                assert_eq!(pending(cx), 0);
                assert_eq!(ask(shell, &phone(), params(&r1, "deny"), cx), stale);
                assert!(receive.try_recv().is_err());

                // The provider reuses its id for a new request: the old answer
                // (a replay, or a card that was left armed) finds nothing, and
                // the new request has an id of its own.
                let replay = view.update(cx, |v, _| {
                    v.mobile_test_wait_on(&[("r1", "Run ls", "ls -la")], AccessMode::Supervised)
                });
                assert_eq!(pending(cx), 1);
                assert_eq!(ask(shell, &phone(), params(&r1, "allow"), cx), stale);
                assert_eq!(pending(cx), 1);
                assert!(replay.try_recv().is_err());
                let reused = shown(&view, cx)[0].request_id.clone();
                assert_ne!(reused, r1);
                // The record is per session and request id.
                assert!(!shell.mobile_claim_answer(id, &r1));
                assert!(shell.mobile_claim_answer(id + 1_000_000, &r1));

                // Deny resolves once too.
                let receive = view.update(cx, |v, _| {
                    v.mobile_test_wait_on(&[("r2", "Edit", "x")], AccessMode::Supervised)
                });
                let r2 = shown(&view, cx)[0].request_id.clone();
                assert_eq!(ask(shell, &phone(), params(&r2, "deny"), cx), Ok(json!({})));
                assert!(matches!(receive.try_recv().unwrap().decision, Decision::Deny));
                assert!(receive.try_recv().is_err());

                // A full-access session is never answered remotely.
                let receive = view.update(cx, |v, _| {
                    v.mobile_test_wait_on(&[("r3", "Run", "rm")], AccessMode::FullAccess)
                });
                let r3 = shown(&view, cx)[0].request_id.clone();
                assert_eq!(ask(shell, &phone(), params(&r3, "allow"), cx), forbidden);
                assert_eq!(pending(cx), 1);
                assert!(receive.try_recv().is_err());
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_remote_allow_needs_the_whole_request_and_a_one_time_option(cx: &mut gpui::TestAppContext) {
        use monocode_core::agent::{AccessMode, Decision};
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                let conversation = shell.mobile_session_id(id);
                let view = shell.sessions[&id].clone();
                let ask = |shell: &mut Shell, request: &str, decision: &str, cx: &mut Context<Shell>| {
                    let params = json!({"conversationId": conversation, "requestId": request, "decision": decision});
                    approvals::dispatch_with(shell, &phone(), "c", &params, true, cx)
                };
                let needs_desktop = Err(policy::Code::NeedsDesktop.failure());

                // U13-2: a cut detail is flagged, cannot be allowed, can be denied.
                let long = "x".repeat(2500);
                let receive = view.update(cx, |v, _| {
                    v.mobile_test_wait_on(&[("t1", "Run", &long)], AccessMode::Supervised)
                });
                let shown_now = shown(&view, cx);
                assert!(shown_now[0].truncated);
                let fields = approvals::fields_with(shell, id, true, cx);
                assert_eq!(fields["approvals"][0]["truncated"], true);
                let t1 = shown_now[0].request_id.clone();
                assert_eq!(ask(shell, &t1, "allow", cx), needs_desktop);
                assert!(receive.try_recv().is_err());
                assert_eq!(shown(&view, cx).len(), 1);
                assert_eq!(ask(shell, &t1, "deny", cx), Ok(json!({})));
                assert!(matches!(receive.try_recv().unwrap().decision, Decision::Deny));

                // U13-1: a request with no one-time allow is never allowed from here.
                let receive = view.update(cx, |v, _| {
                    let rx = v.mobile_test_wait_on(&[("o1", "Run", "ls")], AccessMode::Supervised);
                    v.mobile_test_without_allow_once();
                    rx
                });
                assert!(!shown(&view, cx)[0].truncated);
                let o1 = shown(&view, cx)[0].request_id.clone();
                assert_eq!(ask(shell, &o1, "allow", cx), needs_desktop);
                assert!(receive.try_recv().is_err());
                assert_eq!(ask(shell, &o1, "deny", cx), Ok(json!({})));
                assert!(matches!(receive.try_recv().unwrap().decision, Decision::Deny));
                // N-1: an approval of a remote runtime never offers a one-time allow.
                let receive = view.update(cx, |v, _| {
                    let rx = v.mobile_test_wait_on(&[("2", "Write file", "/repo/file")], AccessMode::Supervised);
                    let snapshot = json!({"session": {"blocks": [{"text": "Write file",
                        "tool": {"title": "Write file", "preview": {"title": "/repo/file"}},
                        "approval": {"requestId": 2}}]}});
                    v.mobile_test_use_approvals(crate::runtime::remote::approvals(&snapshot));
                    rx
                });
                let r2 = shown(&view, cx)[0].request_id.clone();
                assert_eq!(ask(shell, &r2, "allow", cx), needs_desktop);
                assert!(receive.try_recv().is_err());
                assert_eq!(ask(shell, &r2, "deny", cx), Ok(json!({})));
                assert!(matches!(receive.try_recv().unwrap().decision, Decision::Deny));
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_desktop_and_a_remote_device_race_for_one_approval(cx: &mut gpui::TestAppContext) {
        use monocode_core::agent::{AccessMode, Decision};
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                let conversation = shell.mobile_session_id(id);
                let view = shell.sessions[&id].clone();
                let ask = |shell: &mut Shell, request: &str, cx: &mut Context<Shell>| {
                    let params = json!({"conversationId": conversation, "requestId": request, "decision": "allow"});
                    approvals::dispatch_with(shell, &phone(), "c", &params, true, cx)
                };
                // The desktop's own card answers first: the remote answer is stale.
                let receive = view.update(cx, |v, _| {
                    v.mobile_test_wait_on(&[("a1", "Run", "ls")], AccessMode::Supervised)
                });
                let a1 = shown(&view, cx)[0].request_id.clone();
                assert!(view.update(cx, |v, cx| v.decide_notification_request("a1", Decision::Deny, cx)));
                assert!(matches!(receive.try_recv().unwrap().decision, Decision::Deny));
                assert_eq!(
                    ask(shell, &a1, cx),
                    Err(policy::Code::NotPending.failure())
                );
                assert!(receive.try_recv().is_err(), "the provider heard one answer");
                // The remote answer first: the desktop's click is a no-op.
                let receive = view.update(cx, |v, _| {
                    v.mobile_test_wait_on(&[("a2", "Run", "ls")], AccessMode::Supervised)
                });
                let a2 = shown(&view, cx)[0].request_id.clone();
                assert_eq!(ask(shell, &a2, cx), Ok(json!({})));
                assert!(matches!(receive.try_recv().unwrap().decision, Decision::Allow));
                assert!(!view.update(cx, |v, cx| v.decide_notification_request("a2", Decision::Deny, cx)));
                assert!(receive.try_recv().is_err(), "the provider heard one answer");
            })
            .unwrap();
    }

    #[gpui::test]
    fn every_approval_answer_writes_one_audit_line_with_the_decision_and_ids(
        cx: &mut gpui::TestAppContext,
    ) {
        use monocode_core::agent::AccessMode;
        let log =
            std::env::temp_dir().join(format!("monoptah-approval-audit-{}", std::process::id()));
        let _turn = audit::test_log(&log);
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                let conversation = shell.mobile_session_id(id);
                let view = shell.sessions[&id].clone();
                let secret_label = "label-text-never-logged";
                let secret_detail = "detail-text-never-logged";
                let _rx = view.update(cx, |v, _| {
                    v.mobile_test_wait_on(&[("p1", secret_label, secret_detail)], AccessMode::Supervised)
                });
                let r = shown(&view, cx)[0].request_id.clone();
                let ask = |shell: &mut Shell, request: &str, decision: &str, command: &str, cx: &mut Context<Shell>| {
                    let params = json!({"conversationId": conversation, "requestId": request, "decision": decision});
                    approvals::dispatch_with(shell, &phone(), command, &params, true, cx)
                };
                assert!(ask(shell, &r, "allow", "audit-c1", cx).is_ok());
                // The same request again: stale, with its own code on the line.
                assert!(ask(shell, &r, "allow", "audit-c2", cx).is_err());
            })
            .unwrap();
        let mut lines: Vec<Value> = audit::read_recent(&log, 50)
            .into_iter()
            .filter(|line| {
                line["method"] == "session.answerApproval"
                    && line["commandId"]
                        .as_str()
                        .is_some_and(|id| id.starts_with("audit-c"))
            })
            .collect();
        lines.reverse();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0]["outcome"], "ok");
        assert_eq!(lines[0]["decision"], "allow");
        assert_eq!(lines[0]["commandId"], "audit-c1");
        assert!(lines[0]["requestId"].as_str().unwrap().starts_with("ap-"));
        assert!(lines[0]["conversationId"].is_string());
        assert_eq!(lines[1]["outcome"], "denied:not_pending");
        assert_eq!(lines[1]["commandId"], "audit-c2");
        let text = std::fs::read_to_string(log.join(audit::FILE)).unwrap_or_default();
        assert!(!text.contains("never-logged"));
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
    }

    #[gpui::test]
    fn the_answered_set_is_bounded_and_forgets_the_oldest(cx: &mut gpui::TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, _| {
                assert!(shell.mobile_claim_answer(1, "first"));
                assert!(!shell.mobile_claim_answer(1, "first"));
                for number in 0..MAX_ANSWERED {
                    assert!(shell.mobile_claim_answer(2, &number.to_string()));
                }
                // 1 + MAX_ANSWERED pairs were recorded: the oldest is forgotten.
                assert_eq!(shell.mobile.answered.len(), MAX_ANSWERED);
                assert_eq!(shell.mobile.answered_set.len(), MAX_ANSWERED);
                assert!(shell.mobile_claim_answer(1, "first"));
                // A recent one is still refused.
                assert!(!shell.mobile_claim_answer(2, &(MAX_ANSWERED - 1).to_string()));
            })
            .unwrap();
    }

    #[gpui::test]
    fn approval_fields_are_sent_when_enabled_and_clear_with_an_empty_array(
        cx: &mut gpui::TestAppContext,
    ) {
        use monocode_core::agent::AccessMode;
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                let view = shell.sessions[&id].clone();
                let long = "d".repeat(5000);
                let _rx = view.update(cx, |v, _| {
                    v.mobile_test_wait_on(&[("r1", "Run ls", &long)], AccessMode::Supervised)
                });
                let fields = approvals::fields_with(shell, id, true, cx);
                let list = fields["approvals"].as_array().unwrap();
                assert_eq!(list.len(), 1);
                assert!(list[0]["requestId"].as_str().unwrap().starts_with("ap-"));
                assert_eq!(list[0]["truncated"], true);
                let remote_id = list[0]["requestId"].as_str().unwrap().to_owned();
                assert_eq!(list[0]["label"], "Run ls");
                assert_eq!(list[0]["detail"].as_str().unwrap().chars().count(), 2001);
                assert!(list[0]["detail"].as_str().unwrap().ends_with('\u{2026}'));
                let none = Value::Null;
                let turns = [json!({"id": "1", "items": []})];
                let first = Value::Object(fields);
                let (frame, baseline) =
                    watch::update(None, true, false, &none, &turns, false, &none, &first).unwrap();
                assert_eq!(frame["approvals"].as_array().unwrap().len(), 1);
                // Answered: the cleared list is sent once, then not repeated.
                view.update(cx, |v, cx| {
                    // Cut for the device, so it can be denied but never allowed.
                    assert!(v.mobile_decide_approval(&remote_id, true, cx).is_err());
                    assert!(v.mobile_decide_approval(&remote_id, false, cx).is_ok());
                });
                let cleared = Value::Object(approvals::fields_with(shell, id, true, cx));
                assert_eq!(cleared["approvals"], json!([]));
                let (frame, baseline) = watch::update(
                    Some(&baseline),
                    true,
                    false,
                    &none,
                    &turns,
                    false,
                    &none,
                    &cleared,
                )
                .unwrap();
                assert_eq!(frame["approvals"], json!([]));
                assert!(
                    watch::update(
                        Some(&baseline),
                        true,
                        false,
                        &none,
                        &turns,
                        false,
                        &none,
                        &cleared
                    )
                    .is_none()
                );
                // Disabled: no fields at all.
                assert!(approvals::fields_with(shell, id, false, cx).is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_cloud_and_approval_hooks_leave_what_a_phone_sees_unchanged(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                let target = Target::Session(id);
                // A read result gains no field.
                assert!(shell.mobile_read_fields(&target, &phone(), cx).is_empty());
                let read = json!({"id": "c", "turns": [], "busy": false});
                assert_eq!(merge_fields(read.clone(), Map::new()), read);
                // A watch frame with the cloud fields equals one with none.
                let extra = shell.mobile_frame_fields(&target, &phone(), cx);
                assert_eq!(extra, json!({}));
                let none = Value::Null;
                let turns = [json!({"id": "1", "items": []})];
                let plain = watch::update(None, true, false, &none, &turns, false, &none, &none);
                let hooked = watch::update(None, true, false, &none, &turns, false, &none, &extra);
                assert_eq!(plain.unwrap().0, hooked.unwrap().0);
                // A phone has no cloud methods: each is answered as an unknown
                // method was, now with the stable code. A web device's stubs
                // answer the same until their tickets land.
                let unsupported = Err(policy::Code::Unsupported.failure());
                assert_eq!(
                    policy::Code::Unsupported.failure().error,
                    "Unsupported mobile operation"
                );
                for method in [
                    "cloud.instances",
                    "cloud.startOptions",
                    "cloud.stop",
                    "cloud.resume",
                    "cloud.retryStart",
                    "cloud.keepRunning",
                    "cloud.moveToCloud",
                    "cloud.moveToLocal",
                    "cloud.cancelMove",
                    "cloud.unknown",
                ] {
                    assert_eq!(
                        cloud::dispatch(shell, &phone(), method, &json!({}), cx),
                        unsupported,
                        "{method}"
                    );
                }
                assert_eq!(
                    approvals::dispatch(shell, &phone(), "c", &json!({}), cx),
                    Err(policy::Code::Disabled.failure())
                );
                // Archive, delete, send and start are never refused by the
                // hooks, and a send never wakes anything.
                assert_eq!(
                    cloud::before_archive(shell, &phone(), id, &json!({}), window, cx),
                    Ok(cloud::Archive::Local)
                );
                assert_eq!(cloud::before_delete(shell, &phone(), id, cx), Ok(()));
                assert_eq!(
                    cloud::before_send(shell, &phone(), Some(id), &json!({"wake": true}), cx),
                    Ok(cloud::SendPlan::default())
                );
                assert!(!cloud::SendPlan::default().wake);
                assert_eq!(
                    cloud::start_target(shell, &phone(), "/tmp", &json!({}), cx),
                    Ok(None)
                );
                // A phone's session has no cloud binding and no extra project.
                let summary = shell.session_metadata(id, cx).summary;
                let paths = shell.mobile_projects(cx);
                assert_eq!(cloud::catalog_project_of(shell, id, summary, &paths), None);
                assert_eq!(cloud::read_fields(shell, id, &phone(), cx), Map::new());
                assert_eq!(cloud::frame_fields(shell, id, &phone(), cx), Map::new());
            })
            .unwrap();
    }

    #[gpui::test]
    fn saved_and_live_usage_tokens_match_and_shell_routes_continuation_controls(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                shell.sessions[&id].update(cx, |v, cx| v.load(cx))
            })
            .unwrap();
        cx.run_until_parked();
        let conversation = window
            .update(cx, |shell, _, cx| {
                let conversation = shell.mobile_session_id(id);
                shell.sessions[&id].update(cx, |v, cx| {
                    v.mobile_configure(
                        Some((Kind::Codex, Some("fixture-model".into()))),
                        &HashMap::new(),
                        None,
                        cx,
                    );
                    v.settings.usage_limit = Some(monocode_core::usage::Limit {
                        resets_at: Some(monocode_core::usage::now_ms() + 60_000),
                        resume_at_reset: false,
                        no_wake: false,
                    });
                    let token = v.mobile_usage_limit(cx)["token"].clone();
                    v.mobile_resume_usage(&token, Some(true), true, cx).unwrap();
                });
                conversation
            })
            .unwrap();
        cx.run_until_parked();
        window.update(cx, |shell, window, cx| {
            let store = locked(&shell.store).unwrap();
            let summary = shell.session_summaries[&id].clone();
            let saved = Saved { id, settings: store.agent_settings(id).unwrap().unwrap(), rows: store.load(id).unwrap().rows, harness: summary.provider, cwd: summary.cwd, history: None, mono: None, launches: HashMap::new(), emoji: None, chief_relays: HashMap::new(), chief: false };
            drop(store);
            let from_disk = saved_snapshot(&saved).usage_limit;
            let live = shell.with_live_snapshot(&Target::Session(id), &phone(), cx, |s| s.usage_limit.clone()).unwrap();
            assert_eq!(from_disk["token"], live["token"]);
            let params = json!({"conversationId":conversation, "token":from_disk["token"], "enabled":false});
            shell.mobile_session_command(&phone(), "session.resumeUsageAtReset", &params, window, cx).unwrap();
            assert!(!shell.sessions[&id].read(cx).settings.usage_limit.as_ref().unwrap().resume_at_reset);
            assert!(shell.mobile_session_command(&phone(), "session.resumeUsageAtReset", &params, window, cx).unwrap_err().error.contains("changed"));
            shell.sessions[&id].update(cx, |v, _| {
                v.settings.usage_limit.as_mut().unwrap().resets_at = None;
                v.settings.mono = Some(monocode_core::agent::MonoContext { mono: Default::default(), root: "/fixture".into(), executable: "/fixture/binary".into(), browser_database: None, role: Default::default() });
            });
            let token = shell.sessions[&id].read(cx).mobile_usage_limit(cx)["token"].clone();
            let params = json!({"conversationId":conversation, "token":token});
            shell.mobile_session_command(&phone(), "session.resumeUsage", &params, window, cx).unwrap();
            assert!(shell.sessions[&id].read(cx).settings.usage_limit.is_none());
            assert!(shell.mobile_session_command(&phone(), "session.resumeUsage", &params, window, cx).unwrap_err().error.contains("no longer paused"));
            shell.session_summaries.remove(&id);
            assert!(shell.mobile_session_command(&phone(), "session.resumeUsage", &params, window, cx).unwrap_err().error.contains("no longer available"));
        }).unwrap();
    }

    #[gpui::test]
    fn a_compact_window_pick_is_kept_for_a_claude_chat_and_ignored_for_other_harnesses(
        cx: &mut gpui::TestAppContext,
    ) {
        use monocode_core::context::CompactWindow;
        let (window, codex, claude) = super::super::tests::window(cx);
        window
            .update(cx, |shell, window, cx| {
                let pick = |shell: &mut Shell, id: i64, value: Value, window: &mut Window, cx: &mut Context<Shell>| {
                    let params = json!({"conversationId": shell.mobile_session_id(id), "compactWindow": value});
                    shell.mobile_session_command(&phone(), "session.configure", &params, window, cx)
                };
                pick(shell, claude, json!("full"), window, cx).unwrap();
                let context = shell.sessions[&claude].read(cx).mobile_context(cx);
                assert_eq!(shell.sessions[&claude].read(cx).settings.compact_window, Some(CompactWindow::Full));
                assert_eq!(context.compact_window, Some(CompactWindow::Full));
                assert_eq!(context.compact_window_override, Some(CompactWindow::Full));
                // A bad id is refused and changes nothing.
                assert!(pick(shell, claude, json!("huge"), window, cx).is_err());
                assert!(pick(shell, claude, json!(7), window, cx).is_err());
                assert_eq!(shell.sessions[&claude].read(cx).settings.compact_window, Some(CompactWindow::Full));
                // Another harness compacts at its own window: nothing to pick, nothing reported.
                pick(shell, codex, json!("full"), window, cx).unwrap();
                let view = shell.sessions[&codex].read(cx);
                assert_eq!(view.settings.compact_window, None);
                let context = view.mobile_context(cx);
                assert_eq!((context.compact_window, context.compact_window_override), (None, None));
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_handoff_for_a_device_briefs_a_new_session_on_the_same_provider(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, id, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                shell.sessions[&id].update(cx, |v, cx| v.load(cx))
            })
            .unwrap();
        cx.run_until_parked();
        let work = window
            .update(cx, |shell, _, cx| {
                shell.sessions[&id].update(cx, |v, _| {
                    v.settings.compact_window = Some(monocode_core::context::CompactWindow::Full)
                });
                let transfer = shell.sessions[&id].read(cx).mobile_handoff(cx).unwrap();
                assert_eq!(transfer.target.provider, "codex");
                assert_eq!(transfer.cwd, "/work/another-project");
                assert_eq!(transfer.through.len(), 1);
                shell.transfer_work(transfer, cx)
            })
            .unwrap();
        let (summary, settings, prompt) = cx.foreground_executor().block_test(work).unwrap();
        assert_ne!(summary.id, id);
        assert_eq!(summary.provider, "codex");
        assert!(prompt.is_none());
        assert_eq!(
            settings.compact_window,
            Some(monocode_core::context::CompactWindow::Full),
            "the new session compacts where its parent did"
        );
        let handoff = settings.handoff.expect("the new session carries the brief");
        assert_eq!(handoff.from, "codex");
        assert!(
            handoff.brief.contains("History loaded"),
            "{}",
            handoff.brief
        );
        // A running turn is refused.
        window
            .update(cx, |shell, _, cx| {
                shell.sessions[&id].update(cx, |v, _| v.busy = true);
                let refused = shell.sessions[&id].read(cx).mobile_handoff(cx);
                let Err(error) = refused else {
                    panic!("a running turn must refuse the handoff");
                };
                assert!(error.contains("Wait for the current turn"), "{error}");
            })
            .unwrap();
    }

    /// `sessions.handoff` for a Mono's chat or the Chief goes through the host handler, whose
    /// `Target::Mono` / `Target::Chief` branch refuses with the reason and keeps the code.
    #[gpui::test]
    fn a_handoff_of_a_mono_or_the_chief_is_refused_with_the_reason_and_the_code(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let (id, _) = new_mono(&window, cx);
        window
            .update(cx, |shell, window, cx| {
                shell.mono_manager().update(cx, |monos, _| {
                    monos.prefs.monos = true;
                    monos.roster.chief = Some(monocode_core::mono::chief::Chief {
                        enabled: true,
                        ..Default::default()
                    });
                });
                for conversation in [format!("mono:{id}"), policy::CHIEF_CONVERSATION.to_owned()] {
                    let answer = ask(
                        shell,
                        window,
                        cx,
                        &web(None, None),
                        "sessions.handoff",
                        json!({"conversationId": conversation}),
                    );
                    let Some(Err(failure)) = answer else {
                        panic!("{conversation}: the handoff must be refused at once: {answer:?}");
                    };
                    assert_eq!(
                        failure,
                        Failure::coded(
                            policy::Code::UnsupportedTarget.as_str(),
                            zptah_conversation::conversation::MONO_HANDOFF_REFUSAL,
                        ),
                        "{conversation}"
                    );
                    assert!(failure.error.contains("Compact now"), "{failure:?}");
                }
            })
            .unwrap();
    }

    #[test]
    fn saved_usage_state_carries_provider_reset_and_recomputes_eligibility() {
        let reset = monocode_core::usage::now_ms() + 7 * 24 * 3_600_000;
        let mut saved = Saved {
            id: 42,
            settings: Settings {
                usage_limit: Some(monocode_core::usage::Limit {
                    resets_at: Some(reset),
                    resume_at_reset: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            rows: Vec::new(),
            harness: "codex".into(),
            cwd: "/fixture".into(),
            history: None,
            mono: None,
            launches: HashMap::new(),
            emoji: None,
            chief_relays: HashMap::new(),
            chief: false,
        };
        let state = saved_snapshot(&saved).usage_limit;
        assert_eq!(state["resetsAt"], reset);
        assert_eq!(state["canResume"], false);
        assert_eq!(state["resumeAtReset"], true);
        saved.settings.usage_limit.as_mut().unwrap().resets_at =
            Some(monocode_core::usage::now_ms() - 1);
        let state = saved_snapshot(&saved).usage_limit;
        assert_eq!(state["canResume"], true);
        assert_eq!(state["resetLabel"], "Limit has reset");
        saved.cwd = "remote://host/fixture".into();
        let remote = saved_snapshot(&saved).usage_limit;
        assert_eq!(remote["canResume"], false);
        assert_eq!(remote["canAutoResume"], false);
        saved.settings.usage_limit = None;
        assert!(saved_snapshot(&saved).usage_limit.is_null());
    }

    #[test]
    fn model_choices_use_the_same_ids_as_session_cards_and_normalize_back_for_the_cli() {
        let model = monocode_core::catalog::Model {
            alias_target: None,
            id: "claude-opus-5-5".into(),
            name: "Claude Opus 5.5".into(),
            efforts: vec!["high".into()],
            default_effort: Some("high".into()),
            fast: true,
            thinking: false,
            default: true,
            tiers: vec![],
            controls: vec![],
        };
        assert_eq!(
            mobile_catalog::current_model_id(Kind::Claude, None, std::slice::from_ref(&model)),
            "claude:opus-5-5"
        );
        assert_eq!(
            mobile_catalog::current_model_id(
                Kind::Claude,
                Some("opus"),
                std::slice::from_ref(&model)
            ),
            "claude:opus"
        );
        let choice = catalog_model(Kind::Claude, model);
        assert_eq!(choice["id"], "claude:opus-5-5");
        assert_eq!(choice["name"], "Claude Opus 5.5");
        assert_eq!(choice["settings"][0]["value"], "high");
        assert_eq!(
            monocode_core::store::native_model(choice["id"].as_str().unwrap(), "claude").as_deref(),
            Some("claude-opus-5-5")
        );
    }

    #[test]
    fn remote_projects_keep_hidden_providers_in_the_model_sheet() {
        let prefs = crate::settings::Preferences {
            hidden_providers: vec!["claude".into()],
            ..Default::default()
        };
        assert_eq!(hidden_providers(&prefs, "/work/project"), ["claude"]);
        assert!(hidden_providers(&prefs, "remote://env/work/project").is_empty());
    }

    #[test]
    fn a_project_hidden_provider_is_left_out_of_the_model_sheet_for_local_projects() {
        let mut prefs = crate::settings::Preferences {
            hidden_providers: vec!["claude".into()],
            ..Default::default()
        };
        prefs
            .project_providers
            .entry("/work/project".into())
            .or_default()
            .hidden = vec!["codex".into()];
        assert_eq!(
            hidden_providers(&prefs, "/work/project"),
            ["claude", "codex"]
        );
        assert_eq!(hidden_providers(&prefs, "/work/other"), ["claude"]);
        assert!(hidden_providers(&prefs, "remote://env/work/project").is_empty());
    }

    #[test]
    fn an_explicit_phone_provider_without_a_model_uses_its_configured_model() {
        let mut prefs = crate::settings::Preferences {
            default_models: [("claude".into(), "claude-opus-5-5".into())].into(),
            ..Default::default()
        };
        assert_eq!(
            explicit_model(&prefs, "/work/project", Kind::Claude).as_deref(),
            Some("claude-opus-5-5")
        );
        let project = prefs
            .project_providers
            .entry("/work/project".into())
            .or_default();
        project.models = [("claude".into(), "claude-sonnet-5-5".into())].into();
        assert_eq!(
            explicit_model(&prefs, "/work/project", Kind::Claude).as_deref(),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(explicit_model(&prefs, "/work/project", Kind::Codex), None);
    }

    #[test]
    fn an_explicit_phone_provider_that_is_the_default_ignores_the_recent_model() {
        let mut prefs = crate::settings::Preferences {
            recent_models: vec![crate::settings::ModelChoice {
                provider: "claude".into(),
                model: Some("claude-haiku-5-5".into()),
            }],
            ..Default::default()
        };
        let choice = new_chat_choice::resolve(&prefs, "/work/project");
        assert_eq!(choice.kind, Kind::Claude);
        let recent = choice
            .model
            .and_then(|model| monocode_core::store::native_model(&model, "claude"));
        assert_eq!(recent.as_deref(), Some("claude-haiku-5-5"));
        let start = |prefs: &crate::settings::Preferences, chosen, requested: Option<&str>| {
            start_model(
                prefs,
                "/work/project",
                chosen,
                requested.map(Into::into),
                recent.clone(),
            )
        };
        // Omitted: the new-chat default, recent model included.
        assert_eq!(start(&prefs, None, None).as_deref(), recent.as_deref());
        // Explicit without a model: the harness default, not the recent model.
        assert_eq!(start(&prefs, Some(Kind::Claude), None), None);
        prefs
            .default_models
            .insert("claude".into(), "claude-opus-5-5".into());
        assert_eq!(
            start(&prefs, Some(Kind::Claude), None).as_deref(),
            Some("claude-opus-5-5")
        );
        // Explicit with a model: that model.
        assert_eq!(
            start(&prefs, Some(Kind::Claude), Some("claude:sonnet-5-5")).as_deref(),
            Some("claude-sonnet-5-5")
        );
    }

    #[test]
    fn a_remote_proposal_is_never_in_a_local_monos_pending_map() {
        use monocode_core::mono::chief::{Proposal, Route, Surface};
        let make = |route: Route| {
            Proposal::new(
                1,
                7,
                "title",
                "web",
                None,
                route,
                "Run the tests",
                Surface::Desktop,
            )
            .unwrap()
        };
        let local = make(Route::local("mono-one"));
        // The very same Mono id, but on another desktop.
        let remote = make(Route::remote("mono-one", "desktop-two"));
        let direct = make(Route::Direct);
        let all = [local.clone(), remote, direct];
        let found: Vec<&str> = relay_proposals(&all, "mono-one")
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(found, [local.id.as_str()]);
        assert_eq!(relay_proposals(&all, "mono-two").count(), 0);
    }

    #[test]
    fn project_ids_match_the_earlier_desktop_encoding() {
        assert_eq!(project_id("/Users/me/My App"), "%2FUsers%2Fme%2FMy%20App");
        assert_eq!(project_id("C:\\code\\é"), "C%3A%5Ccode%5C%C3%A9");
        assert_eq!(project_id("a-b_c.d!~*'()"), "a-b_c.d!~*'()");
    }

    #[test]
    fn older_page_turns_name_their_page_and_window_turns_do_not() {
        assert_eq!(page_turn("p42t7"), Some((42, 7)));
        assert_eq!(page_turn("p-3t0"), Some((-3, 0)));
        // The loaded window's own turns, and anything malformed, are not pages.
        assert_eq!(page_turn("t7"), None);
        assert_eq!(page_turn("p42"), None);
        assert_eq!(page_turn("pxtn"), None);
    }

    #[test]
    fn messages_need_text_or_files_and_settings_drop_malformed_values() {
        assert!(message_text(&json!({"text": "  "})).is_err());
        assert_eq!(message_text(&json!({"text": " hi "})).unwrap(), "hi");
        assert!(message_text(&json!({"text": "", "attachments": [{}]})).is_ok());
        let settings = model_settings(&json!({"modelSettings": {"effort": "high", "bad": 3}}));
        assert_eq!(settings.len(), 1);
        assert_eq!(settings["effort"], "high");
    }
}
