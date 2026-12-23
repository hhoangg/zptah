use super::*;
use crate::search::recall::{Request, Scope};
use rusqlite::params;
use serde_json::json;

struct Fixture {
    _dir: tempfile::TempDir,
    store: Store,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_monocode(&dir.path().join("monocode.db")).unwrap();
    Fixture { _dir: dir, store }
}

/// A saved session in `cwd` with a user prompt and the assistant's answer.
fn session(store: &Store, cwd: &str, title: &str, user: &str, assistant: &str) -> i64 {
    let id = store.create("claude", cwd).unwrap().id;
    store.title(id, title).unwrap();
    store
        .shared_store_blocks(
            id,
            &[
                json!({"id": format!("u{id}"), "role": "user", "text": user}),
                json!({"id": format!("a{id}"), "role": "assistant", "text": assistant}),
            ],
        )
        .unwrap();
    id
}

fn scope(projects: &[&str], own: &[i64], hidden: &[i64]) -> Scope {
    Scope {
        projects: projects.iter().map(|p| p.to_string()).collect(),
        own: own.iter().copied().collect(),
        hidden: hidden.iter().copied().collect(),
    }
}

fn search(store: &Store, query: &str, scope: &Scope) -> Value {
    store
        .recall_search(
            &Request {
                query: query.into(),
                limit: 8,
                ..Default::default()
            },
            scope,
        )
        .unwrap()
}

fn ids(value: &Value) -> Vec<i64> {
    value["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["sessionId"].as_i64().unwrap())
        .collect()
}

#[test]
fn every_term_first_then_any_term_ranked() {
    let f = fixture();
    let both = session(
        &f.store,
        "/work/app",
        "Deploy",
        "deploy the worker to staging",
        "Done: the worker is on staging",
    );
    let one = session(
        &f.store,
        "/work/app",
        "Docs",
        "write the staging docs",
        "Wrote them",
    );
    let all = scope(&["/work/app"], &[], &[]);
    let found = search(&f.store, "worker staging", &all);
    assert_eq!(found["mode"], "and+or", "{found}");
    let hits = found["hits"].as_array().unwrap();
    assert_eq!(hits[0]["sessionId"], both);
    assert_eq!(hits[0]["match"], "and");
    assert!(hits
        .iter()
        .any(|h| h["sessionId"] == one && h["match"] == "or"));
    // Substring (prefix) terms: "deplo" finds "deploy".
    assert_eq!(ids(&search(&f.store, "deplo", &all)), [both]);
    let hit = &search(&f.store, "deplo", &all)["hits"][0];
    assert_eq!(hit["title"], "Deploy");
    assert_eq!(hit["role"], "user");
    assert_eq!(hit["anchor"], 0);
    assert!(hit["snippet"]
        .as_str()
        .unwrap()
        .contains("deploy the worker"));
    assert!(hit["date"].as_str().unwrap().len() == 10);
}

#[test]
fn many_and_hits_need_no_fallback() {
    let f = fixture();
    for n in 0..4 {
        session(
            &f.store,
            "/work/app",
            &format!("T{n}"),
            "cache layer redis",
            "redis cache ok",
        );
    }
    session(&f.store, "/work/app", "Other", "only redis here", "fine");
    let found = search(&f.store, "redis cache", &scope(&["/work/app"], &[], &[]));
    assert_eq!(found["mode"], "and");
    assert!(found["hits"]
        .as_array()
        .unwrap()
        .iter()
        .all(|h| h["match"] == "and"));
}

#[test]
fn a_mono_sees_its_own_sessions_and_its_projects_only() {
    let f = fixture();
    let mine = session(
        &f.store,
        "/home/me",
        "My chat",
        "remember the zebra plan",
        "ok",
    );
    let other_chat = session(
        &f.store,
        "/work/app",
        "Other Mono",
        "zebra secrets of another Mono",
        "ok",
    );
    let project = session(
        &f.store,
        "/work/app",
        "App work",
        "zebra crossing fix",
        "ok",
    );
    let foreign = session(
        &f.store,
        "/work/elsewhere",
        "Elsewhere",
        "zebra elsewhere",
        "ok",
    );
    let archived = session(
        &f.store,
        "/work/app",
        "Old",
        "zebra in an archived session",
        "ok",
    );
    f.store.set_archived(archived, true).unwrap();
    let mono = scope(&["/work/app"], &[mine], &[mine, other_chat]);
    let mut found = ids(&search(&f.store, "zebra", &mono));
    found.sort();
    let mut expected = vec![mine, project, archived];
    expected.sort();
    assert_eq!(found, expected);
    assert!(!found.contains(&other_chat) && !found.contains(&foreign));
}

#[test]
fn project_and_since_narrow_the_search() {
    let f = fixture();
    let app = session(&f.store, "/work/app", "App", "falcon release", "ok");
    let api = session(&f.store, "/work/api", "Api", "falcon api", "ok");
    let both = scope(&["/work/app", "/work/api"], &[], &[]);
    let narrowed = f
        .store
        .recall_search(
            &Request {
                query: "falcon".into(),
                project: Some("/work/api".into()),
                limit: 8,
                ..Default::default()
            },
            &both,
        )
        .unwrap();
    assert_eq!(ids(&narrowed), [api]);
    let original = f.store.persisted_session_id(app).unwrap();
    f.store
        .conn
        .execute(
            "UPDATE sessions SET updated_at=1000 WHERE id=?1",
            params![original],
        )
        .unwrap();
    let recent = f
        .store
        .recall_search(
            &Request {
                query: "falcon".into(),
                since: Some("2020-01-01".into()),
                limit: 8,
                ..Default::default()
            },
            &both,
        )
        .unwrap();
    assert_eq!(ids(&recent), [api]);
}

#[test]
fn one_session_gives_at_most_three_hits() {
    let f = fixture();
    let id = f.store.create("claude", "/work/app").unwrap().id;
    let blocks: Vec<Value> = (0..8)
        .flat_map(|n| {
            [
                json!({"id": format!("u{n}"), "role": "user", "text": format!("heron question {n}")}),
                json!({"id": format!("a{n}"), "role": "assistant", "text": format!("heron answer {n}")}),
            ]
        })
        .collect();
    f.store.shared_store_blocks(id, &blocks).unwrap();
    let found = search(&f.store, "heron", &scope(&["/work/app"], &[], &[]));
    assert_eq!(found["hits"].as_array().unwrap().len(), recall::PER_SESSION);
}

#[test]
fn nothing_found_suggests_terms_tags_and_projects() {
    let f = fixture();
    session(
        &f.store,
        "/work/app",
        "Billing export fix",
        "billing export",
        "ok",
    );
    session(
        &f.store,
        "/work/app",
        "Billing report",
        "monthly report",
        "ok",
    );
    let mono = scope(&["/work/app"], &[], &[]);
    let found = search(&f.store, "invoice nothing", &mono);
    assert_eq!(found["mode"], "none");
    assert!(found["hits"].as_array().unwrap().is_empty());
    let suggestions = &found["suggestions"];
    assert!(suggestions["terms"].as_array().unwrap().is_empty());
    assert_eq!(suggestions["tags"][0], json!(["billing", 2]));
    assert_eq!(suggestions["projects"][0], json!(["/work/app", 2]));
    // A query with one matching term falls back to any term.
    let partial = search(&f.store, "monthly zzzqqq", &mono);
    assert_eq!(partial["mode"], "or");
    // Words under three characters are ignored, and a query of only those is refused.
    let short = search(&f.store, "an billing", &mono);
    assert_eq!(short["ignored"], json!(["an"]));
    assert!(f
        .store
        .recall_search(
            &Request {
                query: "a b".into(),
                limit: 8,
                ..Default::default()
            },
            &mono
        )
        .is_err());
}

#[test]
fn the_users_search_keeps_archived_sessions_recall_indexed() {
    let f = fixture();
    session(&f.store, "/work/app", "Live", "osprey live", "ok");
    let old = session(&f.store, "/work/app", "Old", "osprey archived", "ok");
    f.store.set_archived(old, true).unwrap();
    let mono = scope(&["/work/app"], &[], &[]);
    assert_eq!(ids(&search(&f.store, "osprey", &mono)).len(), 2);
    let docs = || -> i64 {
        rusqlite::Connection::open(f._dir.path().join("monocode.db.search.sqlite3"))
            .unwrap()
            .query_row("SELECT count(*) FROM docs", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(docs(), 2);
    // The user's search skips the archived session but leaves its cached rows.
    let (hits, _) = f
        .store
        .search_sessions(
            "osprey",
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .unwrap();
    assert!(!hits.is_empty());
    // Titles come from the first message: "osprey live" and "osprey archived".
    assert!(
        hits.iter().all(|h| !h.title.contains("archived")),
        "{:?}",
        hits.iter().map(|h| &h.title).collect::<Vec<_>>()
    );
    assert_eq!(docs(), 2);
}

#[test]
fn an_in_memory_store_has_no_recall() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    assert!(store
        .recall_search(
            &Request {
                query: "anything".into(),
                limit: 8,
                ..Default::default()
            },
            &Scope::default()
        )
        .is_err());
}
