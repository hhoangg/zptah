//! `chief.machines`: the read-only list of linked machines for the web app. It is built from what
//! the primary already holds (the stored roster snapshot, the last `peer.status` answer and the
//! state of each link) and never asks the network, so a page that polls it costs nothing on the
//! other desktops and no model call.
//!
//! Everything that came from the other machine is untrusted: it is cleaned again here (invisible
//! characters stripped, secrets masked, one line, clipped) and capped. It is for human eyes and
//! is not fenced, and ids that are not plain ids are dropped. Data older than the link is never
//! presented as live: each machine carries the age of its roster and of its rows.
use super::Monos;
use super::peer_overview::{
    BRANCH_CHARS, DesktopFact, MONOS_MAX, NAME_CHARS, PROJECT_CHARS, ROWS_BYTES_MAX, TITLE_CHARS,
    clean_line, permission_name, valid_mono_id,
};
use monocode_core::mobile::peer_link::LinkState;
use monocode_core::mobile::peer_wire::{ProjectRef, RosterMono, StatusResult, StatusRow};
use monocode_core::mono::{browser::defense, chief};
use monocode_core::sandboxes;
use serde_json::{Map, Value, json};

/// The most machines listed.
pub(super) const MACHINES_MAX: usize = 8;
/// The most projects listed for one Mono.
const PROJECTS_MAX: usize = 32;
/// Longest reason text kept.
const REASON_CHARS: usize = 160;

/// What is known of one machine, all of it from the primary's own cache.
pub(super) struct MachineInput<'a> {
    pub fact: DesktopFact<'a>,
    /// When the machine was last connected or answered, in the primary's clock.
    pub last_seen: Option<u64>,
    /// The last `peer.status` answer and when it was taken.
    pub rows: Option<&'a (u64, StatusResult)>,
}

/// One line of text from another machine for a human to read: invisible characters stripped
/// first (they could split a secret), secrets masked, whitespace collapsed, clipped.
fn web_line(text: &str, max: usize) -> String {
    let visible = defense::strip_invisible(text);
    // Bounded before masking so a huge string costs little; the clip below is the real cap.
    let bounded: String = visible.chars().take(max.saturating_mul(8)).collect();
    clean_line(&sandboxes::redact(&bounded), max)
}

/// An id of a desktop or a project as the other machine sent it: plain characters only.
fn valid_ref(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

fn project_value(project: &ProjectRef) -> Option<Value> {
    valid_ref(&project.id).then(|| {
        json!({
            "id": project.id,
            "name": web_line(&project.name, PROJECT_CHARS),
        })
    })
}

fn mono_value(mono: &RosterMono) -> Value {
    json!({
        "monoId": mono.mono_id,
        "name": web_line(&mono.name, NAME_CHARS),
        "status": web_line(&mono.status, 16),
        "projects": mono.projects.iter().filter_map(project_value).take(PROJECTS_MAX).collect::<Vec<_>>(),
        "canCommand": mono.can_command,
    })
}

fn row_value(row: &StatusRow) -> Value {
    let owners: Vec<&String> = row.owners.iter().filter(|id| valid_mono_id(id)).collect();
    let mut map = Map::new();
    map.insert("sessionId".into(), json!(row.session_id));
    map.insert("title".into(), json!(web_line(&row.title, TITLE_CHARS)));
    map.insert(
        "project".into(),
        json!(web_line(&row.project, PROJECT_CHARS)),
    );
    if let Some(branch) = row.branch.as_deref() {
        map.insert("branch".into(), json!(web_line(branch, BRANCH_CHARS)));
    }
    map.insert("busy".into(), json!(row.busy));
    map.insert("updatedAt".into(), json!(row.updated_at));
    map.insert("owners".into(), json!(owners));
    Value::Object(map)
}

/// The rows of one machine: at most [`chief::OVERVIEW_MAX`] rows and [`ROWS_BYTES_MAX`] bytes.
/// The flag is true when rows were left out, here or by the other desktop.
fn rows_value(result: &StatusResult) -> (Vec<Value>, bool) {
    let mut kept = Vec::new();
    let mut bytes = 0usize;
    let mut cut = result.cut;
    for row in &result.rows {
        let value = row_value(row);
        let size = value.to_string().len();
        if kept.len() >= chief::OVERVIEW_MAX || bytes + size > ROWS_BYTES_MAX {
            cut = true;
            break;
        }
        bytes += size;
        kept.push(value);
    }
    (kept, cut)
}

fn machine_value(input: &MachineInput, now: u64) -> Option<Value> {
    let fact = &input.fact;
    if !valid_ref(fact.id) {
        return None;
    }
    let mut map = Map::new();
    map.insert("id".into(), json!(fact.id));
    let name = web_line(fact.name, NAME_CHARS);
    map.insert(
        "name".into(),
        json!(if name.is_empty() {
            "Another desktop".to_owned()
        } else {
            name
        }),
    );
    map.insert("state".into(), json!(fact.state.as_str()));
    if let Some(reason) = fact.reason {
        let reason = web_line(reason, REASON_CHARS);
        if !reason.is_empty() {
            map.insert("reason".into(), json!(reason));
        }
    }
    map.insert("permission".into(), permission_name(fact.permission));
    map.insert("canCommand".into(), json!(fact.can_command()));
    if let Some(at) = input.last_seen {
        map.insert("lastSeenAgeMs".into(), json!(now.saturating_sub(at)));
    }
    let monos: Vec<Value> = match fact.snapshot {
        Some(snapshot) => {
            map.insert("snapshotAgeMs".into(), json!(snapshot.age_ms(now)));
            snapshot
                .monos
                .iter()
                .filter(|m| valid_mono_id(&m.mono_id))
                .take(MONOS_MAX)
                .map(mono_value)
                .collect()
        }
        None => Vec::new(),
    };
    map.insert("monos".into(), json!(monos));
    let (rows, cut) = match input.rows {
        Some((at, result)) => {
            map.insert("rowsAgeMs".into(), json!(now.saturating_sub(*at)));
            rows_value(result)
        }
        None => (Vec::new(), false),
    };
    map.insert("rows".into(), json!(rows));
    map.insert("rowsCut".into(), json!(cut));
    Some(Value::Object(map))
}

/// The answer of `chief.machines` for the machines in `inputs` (at most [`MACHINES_MAX`]).
pub(super) fn machines_value(inputs: &[MachineInput], now: u64) -> Value {
    let machines: Vec<Value> = inputs
        .iter()
        .filter_map(|input| machine_value(input, now))
        .take(MACHINES_MAX)
        .collect();
    json!({"enabled": true, "machines": machines})
}

impl Monos {
    /// `chief.machines`: from the cache only. `{enabled: false}` while the Chief is off.
    pub(crate) fn chief_web_machines(&self) -> Value {
        if !self.chief_enabled() {
            return json!({"enabled": false});
        }
        let now = self.peer_now();
        let hub = &self.peer.hub;
        let states: Vec<_> = hub
            .links
            .executors
            .iter()
            .map(|link| hub.state_of(&link.desktop_id))
            .collect();
        let inputs: Vec<MachineInput> = hub
            .links
            .executors
            .iter()
            .zip(&states)
            .map(|(link, (state, reason))| MachineInput {
                fact: DesktopFact {
                    id: &link.desktop_id,
                    name: &link.name,
                    state: *state,
                    reason: reason.as_deref(),
                    permission: hub.permission_of(&link.desktop_id),
                    snapshot: link.snapshot.as_ref(),
                    can_read_sessions: hub.can_read_sessions(&link.desktop_id),
                    busy: &[],
                },
                last_seen: hub.last_seen(&link.desktop_id),
                rows: hub
                    .last_status
                    .get(&link.desktop_id)
                    .filter(|_| *state != LinkState::Revoked),
            })
            .collect();
        machines_value(&inputs, now)
    }
}
