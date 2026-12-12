use super::*;
use crate::{
    store::Store,
    transcript::{Row, Transcript},
};
use std::sync::Arc;

fn row(role: &str, text: &str, first: bool) -> Row {
    Row {
        role: role.into(),
        text: text.into(),
        first,
        sent_at: None,
    }
}

#[test]
fn desktop_title_prefixes_are_hidden_before_search_highlighting() {
    let store = Store::open_monocode(std::path::Path::new(":memory:")).unwrap();
    let mut session = store.create("codex", "/project").unwrap();
    session.title = "codex · Café repair".into();
    let hits = titles(&[session.clone()], "café");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Café repair");
    assert!(hits[0]
        .highlights
        .iter()
        .all(|range| hits[0].title.get(range.clone()).is_some()));
    assert_eq!(hits[0].highlights[0].start, 0);
    let hit = message_hit(&session, 0, "user", "needle", "needle", false).unwrap();
    assert_eq!(hit.meta, "Café repair");
    assert_eq!(session.title, "codex · Café repair");
}

#[test]
fn saved_search_rejoins_messages_is_literal_and_survives_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.db");
    let mut store = Store::open(&path).unwrap();
    let session = store.create("codex", "/other/project").unwrap();
    store
        .write_rows(
            session.id,
            0,
            &[
                row("user", "find the café and ", true),
                row("user", "100%_literal", false),
                row("reasoning", "private reasoning 100%_literal", true),
                row("assistant", "nothing matching", true),
            ],
        )
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let (hits, truncated) = store
        .search_sessions("CAFÉ and 100%_literal", cancel.clone())
        .unwrap();
    assert!(!truncated);
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0].target,
        Target::Message {
            session: session.id,
            row: 0
        }
    );
    assert!(hits[0].title.contains("café and 100%_literal"));
    assert!(store
        .search_sessions("100Xliteral", cancel.clone())
        .unwrap()
        .0
        .is_empty());
    store.set_archived(session.id, true).unwrap();
    assert!(store
        .search_sessions("100%_literal", cancel)
        .unwrap()
        .0
        .is_empty());
}

#[test]
fn cancelled_session_search_does_not_interrupt_later_store_operations() {
    let mut store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let s = store.create("claude", "/a").unwrap();
    store
        .write_rows(s.id, 0, &[row("user", "needle", true)])
        .unwrap();
    assert!(store
        .search_sessions("needle", Arc::new(AtomicBool::new(true)))
        .unwrap()
        .0
        .is_empty());
    store.title(s.id, "renamed").unwrap();
    assert_eq!(
        store
            .search_sessions("needle", Arc::new(AtomicBool::new(false)))
            .unwrap()
            .0
            .len(),
        1
    );
}

#[test]
fn live_search_finds_split_phrases_tools_and_skips_reasoning() {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let s = store.create("codex", "/a").unwrap();
    let mut transcript = Transcript::default();
    transcript.begin("assistant");
    transcript.append(&format!(
        "{}café needle",
        "a".repeat(crate::transcript::ROW_BYTES - 3)
    ));
    transcript.begin("reasoning");
    transcript.append("café needle hidden");
    transcript.begin("tool");
    transcript.append(
        &serde_json::to_string(&crate::tool::ToolCall {
            id: "x".into(),
            name: "Read".into(),
            input: "{\"path\":\"café needle.rs\"}".into(),
            output: "tool output".into(),
            state: crate::tool::ToolState::Completed,
            panel: None,
            display: None,
        })
        .unwrap(),
    );
    let hits = messages(&s, &transcript.rows, "café needle", &AtomicBool::new(false));
    assert_eq!(hits.len(), 2);
    assert!(hits[0].title.contains("café needle"));
    assert!(hits[1].title.contains("café needle.rs"));
}

#[test]
fn grouping_matches_react_limits_order_and_live_deduplication() {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let mut s = store.create("codex", "/a").unwrap();
    s.title = "Search parity".into();
    let mut hits = titles(&[s.clone()], "search");
    for i in 0..30 {
        hits.push(message_hit(&s, i, "assistant", "search here", "search", false).unwrap());
        hits.push(message_hit(&s, i, "assistant", "search live", "search", true).unwrap());
    }
    let all = grouped(hits.clone(), Scope::All);
    assert_eq!(all.len(), 9);
    assert!(matches!(all[0].target, Target::Conversation(_)));
    assert!(all[1..].iter().all(|h| h.title == "search live"));
    assert_eq!(grouped(hits.clone(), Scope::Conversations).len(), 25);
    assert!(grouped(hits, Scope::Files).is_empty());
}

#[test]
fn fuzzy_tokens_filename_priority_and_utf8_ranges_match_react() {
    assert!(fuzzy("İ", "İstanbul").is_some());
    assert!(fuzzy("side srch", "Fix sidebar search").is_some());
    let (_, ranges) = fuzzy("café", "Café search").unwrap();
    assert_eq!(&"Café search"[ranges[3].clone()], "é");
    let files = vec![
        ProjectFile {
            name: "app.rs".into(),
            path: "/a/search/app.rs".into(),
            relative: "search/app.rs".into(),
        },
        ProjectFile {
            name: "search.rs".into(),
            path: "/a/search.rs".into(),
            relative: "search.rs".into(),
        },
    ];
    assert_eq!(filenames(&files, "search", &[])[0].title, "search.rs");
    let preview = snippet(
        &format!("{}café needle{}", "🙂 ".repeat(90), " end".repeat(90)),
        "CAFÉ needle",
    );
    assert!(preview.starts_with('…') && preview.ends_with('…'));
    assert!(preview.contains("café needle"));
}

#[test]
fn unopened_titles_are_searchable_and_the_reader_sees_new_writes() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("search.db")).unwrap();
    let session = store.create("codex", "/another-project").unwrap();
    store
        .title(session.id, "Unopened needle conversation")
        .unwrap();
    store
        .write_rows(session.id, 0, &[row("user", "unrelated body", true)])
        .unwrap();
    let reader = store.search_reader().unwrap().unwrap();
    let flag = Arc::new(AtomicBool::new(false));
    let hits = reader.search_sessions("needle", flag.clone()).unwrap().0;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].target, Target::Conversation(session.id));
    store
        .write_rows(
            session.id,
            1,
            &[row("assistant", "new needle message", true)],
        )
        .unwrap();
    let hits = reader.search_sessions("needle", flag).unwrap().0;
    assert!(hits.iter().any(|h| h.target
        == Target::Message {
            session: session.id,
            row: 1
        }));
}

/// Two thread sessions of one Mono and one of another, as the Threads surface keeps them.
type ThreadSessions = Vec<(String, i64)>;

fn thread_store(dir: &std::path::Path) -> (Store, ThreadSessions, ThreadSessions) {
    let mut store = Store::open(&dir.join("threads.db")).unwrap();
    let mut mine = Vec::new();
    let mut other = Vec::new();
    for (thread, mono_threads, text) in [
        ("t1", true, "Please deploy the Release build"),
        ("t2", true, "Nothing to see here"),
        ("t3", false, "The RELEASE of the other Mono"),
    ] {
        let session = store.create("codex", "/project").unwrap();
        store
            .write_rows(
                session.id,
                0,
                &[
                    row("user", "hello", true),
                    row("assistant", text, true),
                    row("assistant", "second reply about release notes", true),
                ],
            )
            .unwrap();
        let pair = (thread.to_owned(), session.id);
        if mono_threads {
            mine.push(pair);
        } else {
            other.push(pair);
        }
    }
    (store, mine, other)
}

#[test]
fn thread_replies_are_found_case_insensitively_per_mono_and_follow_new_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, mine, other) = thread_store(dir.path());
    let cancel = Arc::new(AtomicBool::new(false));
    let hits = |store: &Store, mono: &str, text: &str, list: &[(String, i64)]| {
        store
            .thread_reply_hits(mono, text, list, 50, &cancel)
            .unwrap()
            .into_iter()
            .map(|h| (h.thread_id, h.row_ix))
            .collect::<Vec<_>>()
    };
    let found = hits(&store, "m1", "RELEASE", &mine);
    assert!(found.contains(&("t1".to_owned(), 1)), "{found:?}");
    assert!(found.contains(&("t1".to_owned(), 2)), "{found:?}");
    assert!(found.contains(&("t2".to_owned(), 2)), "{found:?}");
    assert!(
        found.iter().all(|(thread, _)| thread != "t3"),
        "another Mono's thread never matches: {found:?}"
    );
    // The other Mono is searched on its own, from the same cache.
    let found = hits(&store, "m2", "release", &other);
    assert!(found.iter().all(|(thread, _)| thread == "t3"), "{found:?}");
    assert!(!found.is_empty());
    // A text under three characters falls back to LIKE; the root rows are not replies of t2.
    let short = hits(&store, "m1", "he", &mine);
    assert!(short.contains(&("t1".to_owned(), 0)), "{short:?}");
    assert!(hits(&store, "m1", "nothing at all", &mine).is_empty());
    // A new reply changes the fingerprint, so the cache is refreshed for that session.
    store
        .write_rows(
            mine[1].1,
            3,
            &[row("assistant", "A brand new zebra reply", true)],
        )
        .unwrap();
    assert_eq!(
        hits(&store, "m1", "ZEBRA", &mine),
        vec![("t2".to_owned(), 3)]
    );
}

#[test]
fn thread_replies_fall_back_to_a_scan_without_a_cache_file() {
    let mut store = Store::open_monocode(std::path::Path::new(":memory:")).unwrap();
    let session = store.create("codex", "/project").unwrap();
    store
        .write_rows(session.id, 0, &[row("assistant", "Find the Needle", true)])
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let hits = store
        .thread_reply_hits("m", "needle", &[("t".into(), session.id)], 10, &cancel)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].thread_id.as_str(), hits[0].row_ix), ("t", 0));
}

#[test]
fn the_cache_version_changed_so_old_caches_rebuild_with_the_thread_columns() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("old.db");
    let path = index::path_for(&database).unwrap();
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE docs(session_id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, capped INTEGER NOT NULL);
             INSERT INTO docs VALUES('1','x',0); PRAGMA user_version=12345;",
        )
        .unwrap();
    }
    let index = index::Index::open(&database, Arc::new(AtomicBool::new(false))).unwrap();
    assert!(
        index.docs().unwrap().is_empty(),
        "the old cache was rebuilt"
    );
}
