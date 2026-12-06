//! `chief.machines`: the read-only list of linked machines for the web. Built from the cache
//! only, cleaned again, capped, and never presenting old data as live. The clock is a number
//! the test passes, so nothing here waits.
use super::chief_tests::world;
use super::peer_hub::ConnFactory;
use super::peer_machines::{MACHINES_MAX, MachineInput, machines_value};
use super::peer_overview::{DesktopFact, MONOS_MAX, ROWS_BYTES_MAX};
use super::peer_primary::PeerPrimary;
use gpui::TestAppContext;
use monocode_core::mobile::{
    peer_link::{
        LinkState,
        live::{PeerConn, PrimaryPrep},
        store::{ExecutorLink, PeerLinks},
    },
    peer_wire::{ExecutorSnapshot, ProjectRef, RosterMono, StatusResult, StatusRow},
    policy::Permission,
};
use serde_json::{Value, json};

const T0: u64 = 1_700_000_000_000;

fn mono(id: &str, name: &str, can_command: bool) -> RosterMono {
    RosterMono {
        mono_id: id.into(),
        name: name.into(),
        status: "idle".into(),
        projects: vec![ProjectRef {
            id: "p1".into(),
            name: "api".into(),
        }],
        can_command,
        session_ids: vec![1],
        ..Default::default()
    }
}

fn row(session: i64, title: &str) -> StatusRow {
    StatusRow {
        session_id: session,
        title: title.into(),
        project: "api".into(),
        branch: Some("main".into()),
        busy: true,
        updated_at: T0 - 5_000,
        owners: vec!["m-build".into()],
    }
}

fn snapshot(at: u64, monos: Vec<RosterMono>) -> ExecutorSnapshot {
    ExecutorSnapshot {
        taken_at: at,
        monos,
        ..Default::default()
    }
}

/// One machine's input. `rows` is the last status answer with its time.
fn input<'a>(
    id: &'a str,
    name: &'a str,
    state: LinkState,
    snap: Option<&'a ExecutorSnapshot>,
    rows: Option<&'a (u64, StatusResult)>,
) -> MachineInput<'a> {
    MachineInput {
        fact: DesktopFact {
            id,
            name,
            state,
            reason: None,
            permission: None,
            snapshot: snap,
            can_read_sessions: false,
            busy: &[],
        },
        last_seen: Some(T0 - 60_000),
        rows,
    }
}

fn one(input: &MachineInput, now: u64) -> Value {
    let out = machines_value(std::slice::from_ref(input), now);
    out["machines"][0].clone()
}

#[test]
fn a_connected_machine_has_the_documented_shape() {
    let snap = snapshot(T0 - 30_000, vec![mono("m-build", "Build", true)]);
    let rows = (
        T0 - 10_000,
        StatusResult {
            rows: vec![row(7, "Fix the parser")],
            cut: false,
        },
    );
    let mut item = input(
        "exec-1",
        "workstation",
        LinkState::Connected,
        Some(&snap),
        Some(&rows),
    );
    item.fact.permission = Some(Permission::Control);
    let out = machines_value(&[item], T0);
    assert_eq!(out["enabled"], json!(true));
    assert_eq!(
        out["machines"][0],
        json!({
            "id": "exec-1",
            "name": "workstation",
            "state": "connected",
            "permission": "control",
            "canCommand": true,
            "lastSeenAgeMs": 60_000,
            "snapshotAgeMs": 30_000,
            "monos": [{
                "monoId": "m-build",
                "name": "Build",
                "status": "idle",
                "projects": [{"id": "p1", "name": "api"}],
                "canCommand": true,
            }],
            "rows": [{
                "sessionId": 7,
                "title": "Fix the parser",
                "project": "api",
                "branch": "main",
                "busy": true,
                "updatedAt": T0 - 5_000,
                "owners": ["m-build"],
            }],
            "rowsAgeMs": 10_000,
            "rowsCut": false,
        })
    );
}

#[test]
fn a_machine_that_was_never_read_has_no_ages_and_no_rows() {
    let mut item = input("exec-1", "box", LinkState::Pending, None, None);
    item.last_seen = None;
    let machine = one(&item, T0);
    assert_eq!(machine["state"], "pending");
    assert_eq!(machine["permission"], Value::Null);
    assert_eq!(machine["canCommand"], false);
    assert_eq!(machine["monos"], json!([]));
    assert_eq!(machine["rows"], json!([]));
    for key in ["lastSeenAgeMs", "snapshotAgeMs", "rowsAgeMs", "reason"] {
        assert!(machine.get(key).is_none(), "{key}");
    }
}

#[test]
fn an_offline_or_revoked_machine_still_lists_with_the_age_of_what_is_known() {
    let snap = snapshot(T0 - 3_600_000, vec![mono("m-build", "Build", true)]);
    let rows = (
        T0 - 3_000_000,
        StatusResult {
            rows: vec![row(7, "Old news")],
            cut: false,
        },
    );
    for (state, name) in [
        (LinkState::Offline, "offline"),
        (LinkState::Revoked, "revoked"),
    ] {
        let mut item = input("exec-1", "box", state, Some(&snap), Some(&rows));
        item.fact.reason = Some("The connection to the relay was lost");
        item.fact.permission = Some(Permission::Control);
        let machine = one(&item, T0);
        assert_eq!(machine["state"], name);
        assert_eq!(machine["reason"], "The connection to the relay was lost");
        // Never a live state: a machine that is not connected cannot be commanded.
        assert_eq!(machine["canCommand"], false);
        assert_eq!(machine["snapshotAgeMs"], 3_600_000);
        assert_eq!(machine["rowsAgeMs"], 3_000_000);
        assert_eq!(machine["rows"][0]["title"], "Old news");
    }
}

#[test]
fn a_clock_that_went_back_gives_age_zero() {
    let snap = snapshot(T0 + 5_000, vec![]);
    let rows = (T0 + 5_000, StatusResult::default());
    let mut item = input(
        "exec-1",
        "box",
        LinkState::Connected,
        Some(&snap),
        Some(&rows),
    );
    item.last_seen = Some(T0 + 5_000);
    let machine = one(&item, T0);
    assert_eq!(machine["snapshotAgeMs"], 0);
    assert_eq!(machine["rowsAgeMs"], 0);
    assert_eq!(machine["lastSeenAgeMs"], 0);
}

#[test]
fn remote_text_is_cleaned_again_and_not_fenced() {
    let token = format!("{}{}", "ghp_", "abcdefghijklmnopqrstuvwxyz0123456789");
    let hidden = "Fix\u{200b} the\u{202e} bug\u{feff}";
    let snap = snapshot(
        T0,
        vec![mono(
            "m-build",
            &format!("Bu\u{200d}ild\nnight {token}"),
            false,
        )],
    );
    let mut bad = row(1, &format!("{hidden} with {token}"));
    bad.project = "api\n\n  server".into();
    bad.branch = Some(format!("feat/{token}"));
    let rows = (
        T0,
        StatusResult {
            rows: vec![bad],
            cut: false,
        },
    );
    let name = format!("work\u{200b}station {token}");
    let machine = one(
        &input(
            "exec-1",
            &name,
            LinkState::Connected,
            Some(&snap),
            Some(&rows),
        ),
        T0,
    );
    let text = machine.to_string();
    assert!(!text.contains(&token), "{text}");
    assert!(!text.contains('\u{200b}') && !text.contains('\u{202e}') && !text.contains('\u{feff}'));
    assert!(!text.contains("<<<"), "text is not fenced: {text}");
    assert_eq!(machine["monos"][0]["name"], "Build night [redacted]");
    assert_eq!(machine["rows"][0]["title"], "Fix the bug with [redacted]");
    assert_eq!(machine["rows"][0]["project"], "api server");
    assert_eq!(machine["rows"][0]["branch"], "feat/[redacted]");
    assert_eq!(machine["name"], "workstation [redacted]");
}

#[test]
fn over_long_text_is_clipped() {
    let long = "x y ".repeat(500);
    let snap = snapshot(T0, vec![mono("m-build", &long, false)]);
    let mut big = row(1, &long);
    big.project = long.clone();
    big.branch = Some(long.clone());
    let rows = (
        T0,
        StatusResult {
            rows: vec![big],
            cut: false,
        },
    );
    let machine = one(
        &input(
            "exec-1",
            &long,
            LinkState::Connected,
            Some(&snap),
            Some(&rows),
        ),
        T0,
    );
    assert!(machine["name"].as_str().unwrap().chars().count() <= 60);
    assert!(
        machine["monos"][0]["name"]
            .as_str()
            .unwrap()
            .chars()
            .count()
            <= 60
    );
    assert!(
        machine["rows"][0]["title"]
            .as_str()
            .unwrap()
            .chars()
            .count()
            <= 160
    );
    assert!(
        machine["rows"][0]["project"]
            .as_str()
            .unwrap()
            .chars()
            .count()
            <= 120
    );
    assert!(
        machine["rows"][0]["branch"]
            .as_str()
            .unwrap()
            .chars()
            .count()
            <= 80
    );
}

#[test]
fn an_empty_name_reads_as_another_desktop() {
    let machine = one(
        &input("exec-1", " \u{200b} ", LinkState::Off, None, None),
        T0,
    );
    assert_eq!(machine["name"], "Another desktop");
}

#[test]
fn ids_that_are_not_plain_ids_are_dropped() {
    let mut weird = mono("bad id <x>", "Weird", false);
    weird.projects.push(ProjectRef {
        id: "p 2\n<b>".into(),
        name: "hidden".into(),
    });
    let mut keeps = mono("m-ok", "Ok", false);
    keeps.projects.push(ProjectRef {
        id: "p 2\n<b>".into(),
        name: "hidden".into(),
    });
    let snap = snapshot(T0, vec![weird, keeps]);
    let mut owned = row(1, "t");
    owned.owners = vec!["m-ok".into(), "x<y>".into()];
    let rows = (
        T0,
        StatusResult {
            rows: vec![owned],
            cut: false,
        },
    );
    let machine = one(
        &input(
            "exec-1",
            "box",
            LinkState::Connected,
            Some(&snap),
            Some(&rows),
        ),
        T0,
    );
    let monos = machine["monos"].as_array().unwrap();
    assert_eq!(monos.len(), 1);
    assert_eq!(monos[0]["monoId"], "m-ok");
    assert_eq!(monos[0]["projects"], json!([{"id": "p1", "name": "api"}]));
    assert_eq!(machine["rows"][0]["owners"], json!(["m-ok"]));
    // A machine whose own id is not a plain id is not listed at all.
    let bad = input("exec <1>", "box", LinkState::Connected, None, None);
    assert_eq!(machines_value(&[bad], T0)["machines"], json!([]));
}

#[test]
fn machines_monos_and_rows_are_capped() {
    let many: Vec<RosterMono> = (0..MONOS_MAX + 20)
        .map(|n| mono(&format!("m-{n}"), "Mono", false))
        .collect();
    let snap = snapshot(T0, many);
    let rows: Vec<StatusRow> = (0..400).map(|n| row(n, &"t".repeat(150))).collect();
    let result = (T0, StatusResult { rows, cut: false });
    let items: Vec<MachineInput> = (0..MACHINES_MAX + 4)
        .map(|_| {
            input(
                "exec-1",
                "box",
                LinkState::Connected,
                Some(&snap),
                Some(&result),
            )
        })
        .collect();
    let out = machines_value(&items, T0);
    let machines = out["machines"].as_array().unwrap();
    assert_eq!(machines.len(), MACHINES_MAX);
    for machine in machines {
        assert_eq!(machine["monos"].as_array().unwrap().len(), MONOS_MAX);
        let listed = machine["rows"].as_array().unwrap();
        assert!(listed.len() < 400 && !listed.is_empty());
        assert_eq!(machine["rowsCut"], true);
        let bytes: usize = listed.iter().map(|r| r.to_string().len()).sum();
        assert!(bytes <= ROWS_BYTES_MAX, "{bytes}");
    }
}

#[test]
fn a_cut_answer_stays_marked_cut() {
    let rows = (
        T0,
        StatusResult {
            rows: vec![row(1, "t")],
            cut: true,
        },
    );
    let machine = one(
        &input("exec-1", "box", LinkState::Connected, None, Some(&rows)),
        T0,
    );
    assert_eq!(machine["rowsCut"], true);
}

// ---- From the manager: cache only ----

/// A factory that fails the test if anything tries to open a link.
struct NoLinks;

impl ConnFactory for NoLinks {
    fn open(
        &mut self,
        _: &ExecutorLink,
        _: Option<&PrimaryPrep>,
    ) -> Result<Box<dyn PeerConn>, String> {
        panic!("chief.machines must not open a link");
    }
    fn live(&self) -> bool {
        false
    }
}

#[gpui::test]
fn the_manager_answers_from_its_cache_and_is_off_with_the_chief(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    let mut links = PeerLinks::default();
    {
        let link = links.entry("exec-1");
        link.name = "workstation".into();
        link.enabled = true;
        link.snapshot = Some(snapshot(T0 - 90_000, vec![mono("m-build", "Build", true)]));
    }
    w.manager.update(cx, |m, _| {
        m.peer = PeerPrimary::with(links, Box::new(NoLinks));
        m.peer.clock = Some(T0);
        m.peer.hub.last_status.insert(
            "exec-1".into(),
            (
                T0 - 20_000,
                StatusResult {
                    rows: vec![row(7, "Fix the parser")],
                    cut: false,
                },
            ),
        );
    });
    let out = w.manager.update(cx, |m, _| m.chief_web_machines());
    assert_eq!(out["enabled"], true);
    let machine = &out["machines"][0];
    assert_eq!(machine["id"], "exec-1");
    assert_eq!(machine["name"], "workstation");
    // No live link: not connected, so it can never be commanded and never reads as live.
    assert_ne!(machine["state"], "connected");
    assert_eq!(machine["canCommand"], false);
    assert_eq!(machine["snapshotAgeMs"], 90_000);
    assert_eq!(machine["rowsAgeMs"], 20_000);
    assert_eq!(machine["rows"][0]["title"], "Fix the parser");
    // No links at all: an empty list, not an error.
    w.manager.update(cx, |m, _| {
        m.peer = PeerPrimary::with(PeerLinks::default(), Box::new(NoLinks));
    });
    let empty = w.manager.update(cx, |m, _| m.chief_web_machines());
    assert_eq!(empty, json!({"enabled": true, "machines": []}));
    // The Chief off: nothing is listed.
    w.manager
        .update(cx, |m, cx| m.update_chief(|c| c.enabled = false, cx));
    let off = w.manager.update(cx, |m, _| m.chief_web_machines());
    assert_eq!(off, json!({"enabled": false}));
}
