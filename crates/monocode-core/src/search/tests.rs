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

use crate::mono::threads::{
    self as threads, HitCursor, MonoThread, ThreadFilter, ThreadSource, ThreadStatus,
};

/// A thread of `mono` with a session holding one user row and the given assistant replies.
fn add_thread(
    store: &mut Store,
    conn: &rusqlite::Connection,
    mono: &str,
    id: &str,
    root: &str,
    replies: &[&str],
    at: u64,
) -> i64 {
    let session = store.create("codex", "/project").unwrap();
    let mut rows = vec![row("user", "hello", true)];
    rows.extend(replies.iter().map(|text| row("assistant", text, true)));
    store.write_rows(session.id, 0, &rows).unwrap();
    let mut t = MonoThread::new(mono, ThreadSource::You, "You", root, ThreadStatus::Done, at);
    t.id = id.into();
    t.session_id = Some(session.id);
    threads::insert(conn, &t).unwrap();
    session.id
}

fn thread_store(dir: &std::path::Path) -> (Store, rusqlite::Connection) {
    let store = Store::open(&dir.join("threads.db")).unwrap();
    let conn = threads::open(&store).unwrap();
    threads::ensure_schema(&conn).unwrap();
    (store, conn)
}

fn pass(store: &Store, conn: &rusqlite::Connection, mono: &str) -> usize {
    let cancel = Arc::new(AtomicBool::new(false));
    store.refresh_thread_replies(conn, mono, &cancel).unwrap()
}

/// The index of the store, made if it is not there yet, with a trigger that makes writing the
/// replies of a thread whose text has `boom` fail (an index that cannot be written).
fn index_that_rejects_boom(dir: &std::path::Path) {
    drop(index::Index::open(&dir.join("threads.db"), Arc::new(AtomicBool::new(false))).unwrap());
    rusqlite::Connection::open(dir.join("threads.db.search.sqlite3"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_boom BEFORE INSERT ON rows WHEN new.text LIKE '%boom%'
             BEGIN SELECT RAISE(ABORT, 'index is read only'); END;",
        )
        .unwrap();
}

fn page(
    store: &Store,
    conn: &rusqlite::Connection,
    mono: &str,
    text: &str,
    filter: &ThreadFilter,
    after: Option<&HitCursor>,
    limit: usize,
) -> threads::HitPage {
    let cancel = Arc::new(AtomicBool::new(false));
    store
        .thread_search_page(
            conn,
            &threads::open_at(store).unwrap().1,
            mono,
            text,
            filter,
            after,
            limit,
            &cancel,
        )
        .unwrap()
}

fn ids(page: &threads::HitPage) -> Vec<&str> {
    page.hits.iter().map(|h| h.thread.id.as_str()).collect()
}

#[test]
fn thread_search_finds_roots_and_replies_per_mono_case_insensitively() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    add_thread(
        &mut store,
        &conn,
        "m1",
        "t1",
        "Deploy plan",
        &[
            "Please deploy the Release build",
            "second reply about release notes",
        ],
        10,
    );
    add_thread(
        &mut store,
        &conn,
        "m1",
        "t2",
        "Nothing here",
        &["Nothing to see"],
        20,
    );
    add_thread(&mut store, &conn, "m1", "t4", "Release root post", &[], 30);
    add_thread(
        &mut store,
        &conn,
        "m2",
        "t3",
        "Other",
        &["The RELEASE of the other Mono"],
        40,
    );
    assert_eq!(pass(&store, &conn, "m1"), 3);
    assert_eq!(pass(&store, &conn, "m2"), 1);
    assert_eq!(
        pass(&store, &conn, "m1"),
        0,
        "nothing changed, nothing indexed"
    );
    let all = ThreadFilter::default();
    let found = page(&store, &conn, "m1", "RELEASE", &all, None, 10);
    let mut got = ids(&found);
    got.sort();
    assert_eq!(
        got,
        vec!["t1", "t4"],
        "one hit per thread, never another Mono's"
    );
    let t1 = found.hits.iter().find(|h| h.thread.id == "t1").unwrap();
    assert_eq!(
        t1.excerpt.as_ref().map(|e| e.1),
        Some(1),
        "the lowest row of the best reply"
    );
    assert!(found
        .hits
        .iter()
        .find(|h| h.thread.id == "t4")
        .unwrap()
        .excerpt
        .is_none());
    assert_eq!(
        ids(&page(&store, &conn, "m2", "release", &all, None, 10)),
        vec!["t3"]
    );
    // A text under three characters takes the LIKE path.
    let short = page(&store, &conn, "m1", "he", &all, None, 10);
    let mut short_ids = ids(&short);
    short_ids.sort();
    assert_eq!(
        short_ids,
        vec!["t1", "t2", "t4"],
        "root and reply rows containing `he`"
    );
    assert!(ids(&page(&store, &conn, "m1", "nothing at all", &all, None, 10)).is_empty());
    assert!(ids(&page(&store, &conn, "m1", "  ", &all, None, 10)).is_empty());
}

#[test]
fn thread_search_dedupes_and_filters_before_the_limit_and_pages_by_keyset() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    // One thread with many matching replies must not crowd the others out of a page.
    let many: Vec<String> = (0..60).map(|n| format!("zebra reply {n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    add_thread(&mut store, &conn, "m", "hot", "hot", &many, 90);
    for (id, at) in [("a", 5), ("b", 5), ("c", 5), ("d", 9)] {
        add_thread(&mut store, &conn, "m", id, "plain", &["a zebra here"], at);
    }
    let mut failed = threads::get(&conn, "c").unwrap().unwrap();
    failed.status = ThreadStatus::Failed;
    threads::delete(&conn, "c").unwrap();
    threads::insert(&conn, &failed).unwrap();
    pass(&store, &conn, "m");
    let all = ThreadFilter::default();
    // Walk by two with a keyset cursor: no gap, no duplicate, one row per thread.
    let mut walked = Vec::new();
    let mut after: Option<HitCursor> = None;
    let mut pages = 0;
    loop {
        let found = page(&store, &conn, "m", "zebra", &all, after.as_ref(), 2);
        walked.extend(ids(&found).into_iter().map(str::to_owned));
        pages += 1;
        match found.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    assert_eq!(pages, 3);
    let mut sorted = walked.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), 5, "{walked:?}");
    assert_eq!(walked.len(), 5, "{walked:?}");
    // The chip is applied in SQL: the one failed thread is on the first page.
    let only = ThreadFilter {
        status: Some(ThreadStatus::Failed),
        ..Default::default()
    };
    let found = page(&store, &conn, "m", "zebra", &only, None, 1);
    assert_eq!(ids(&found), vec!["c"]);
    assert!(found.next.is_none());
}

#[test]
fn thread_search_pages_stay_whole_when_the_index_changes_between_two_reads() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    // Four threads with the same text rank alike: the newest activity orders them.
    for (id, at) in [("a", 40), ("b", 30), ("c", 20), ("d", 10)] {
        add_thread(&mut store, &conn, "m", id, "plain", &["a zebra here"], at);
    }
    pass(&store, &conn, "m");
    let all = ThreadFilter::default();
    let first = page(&store, &conn, "m", "zebra", &all, None, 2);
    assert_eq!(ids(&first), vec!["a", "b"]);
    // Between the reads the first thread of page one becomes the oldest (a reply moved the
    // activity) and more text joins the cache, which shifts every `bm25` rank.
    conn.execute(
        "UPDATE mono_threads SET last_activity_at=1 WHERE id='a'",
        [],
    )
    .unwrap();
    add_thread(&mut store, &conn, "m", "e", "plain", &["zebra zebra"], 5);
    pass(&store, &conn, "m");
    let mut walked: Vec<String> = ids(&first).into_iter().map(str::to_owned).collect();
    let mut after = first.next;
    for _ in 0..10 {
        let Some(cursor) = after.take() else {
            break;
        };
        let found = page(&store, &conn, "m", "zebra", &all, Some(&cursor), 2);
        walked.extend(ids(&found).into_iter().map(str::to_owned));
        after = found.next;
    }
    let mut sorted = walked.clone();
    sorted.sort();
    assert_eq!(sorted, vec!["a", "b", "c", "d", "e"], "{walked:?}");
    assert_eq!(walked.len(), 5, "no thread repeats: {walked:?}");
}

#[test]
fn the_reply_pass_goes_on_after_a_thread_that_cannot_be_indexed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    // The first thread (by `seq`) has a transcript that cannot be read.
    let bad = add_thread(&mut store, &conn, "m", "bad", "plain", &["a zebra here"], 1);
    rusqlite::Connection::open(dir.path().join("threads.db"))
        .unwrap()
        .execute(
            "UPDATE native_rows SET body=x'ff00' WHERE session_id=?1",
            [bad],
        )
        .unwrap();
    add_thread(&mut store, &conn, "m", "ok", "plain", &["a zebra here"], 2);
    assert_eq!(
        pass(&store, &conn, "m"),
        1,
        "the readable thread is indexed"
    );
    let found = page(
        &store,
        &conn,
        "m",
        "zebra",
        &ThreadFilter::default(),
        None,
        10,
    );
    assert_eq!(ids(&found), vec!["ok"]);
}

#[test]
fn the_reply_pass_stops_at_an_error_of_the_index_instead_of_failing_every_thread() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    add_thread(&mut store, &conn, "m", "a", "plain", &["a zebra here"], 1);
    add_thread(&mut store, &conn, "m", "b", "plain", &["a zebra here"], 2);
    // The index exists and has its current version, but the table of docs cannot be read.
    drop(
        index::Index::open(
            &dir.path().join("threads.db"),
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap(),
    );
    rusqlite::Connection::open(dir.path().join("threads.db.search.sqlite3"))
        .unwrap()
        .execute_batch("DROP TABLE docs; CREATE VIEW docs AS SELECT 1 AS session_id;")
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let result = store.refresh_thread_replies(&conn, "m", &cancel);
    assert!(
        result.is_err(),
        "an error of the index ends the pass: {result:?}"
    );
}

#[test]
fn the_reply_pass_stops_at_an_error_of_the_main_store_instead_of_failing_every_thread() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    add_thread(&mut store, &conn, "m", "a", "plain", &["a zebra here"], 1);
    add_thread(&mut store, &conn, "m", "b", "plain", &["a zebra here"], 2);
    // The index is fine, but the transcripts of the main store cannot be read.
    rusqlite::Connection::open(dir.path().join("threads.db"))
        .unwrap()
        .execute_batch("DROP TABLE native_rows;")
        .unwrap();
    let before = crate::store::thread_index_ops();
    let cancel = Arc::new(AtomicBool::new(false));
    let error = store
        .refresh_thread_replies(&conn, "m", &cancel)
        .expect_err("an error of the main store ends the pass");
    assert_eq!(error.indexed, 0);
    assert!(error.message.contains("native_rows"), "{}", error.message);
    assert_eq!(
        crate::store::thread_index_ops() - before,
        1,
        "the second thread was not tried: the error is not about one thread"
    );
}

#[test]
fn the_reply_pass_stops_when_the_main_store_cannot_name_the_session_of_a_thread() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    // A remote session (negative id) whose record cannot be read: the store failed, not the thread.
    let mut remote = MonoThread::new(
        "m",
        ThreadSource::You,
        "You",
        "plain",
        ThreadStatus::Done,
        1,
    );
    remote.id = "remote".into();
    remote.session_id = Some(-7);
    threads::insert(&conn, &remote).unwrap();
    add_thread(&mut store, &conn, "m", "ok", "plain", &["a zebra here"], 2);
    store
        .save_setting("remote-sessions.v1", "not json")
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let error = store
        .refresh_thread_replies(&conn, "m", &cancel)
        .expect_err("a store that cannot answer ends the pass");
    assert!(
        error.message.contains("Cannot read remote sessions"),
        "{}",
        error.message
    );
    assert_eq!(error.indexed, 0, "the thread after it was not tried");
}

#[test]
fn the_reply_pass_stops_when_the_index_cannot_be_written() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    add_thread(&mut store, &conn, "m", "a", "plain", &["boom one"], 1);
    add_thread(&mut store, &conn, "m", "b", "plain", &["boom two"], 2);
    index_that_rejects_boom(dir.path());
    let before = crate::store::thread_index_ops();
    let cancel = Arc::new(AtomicBool::new(false));
    let error = store
        .refresh_thread_replies(&conn, "m", &cancel)
        .expect_err("a write error of the index ends the pass");
    assert_eq!(error.indexed, 0);
    assert!(error.message.contains("read only"), "{}", error.message);
    assert_eq!(
        crate::store::thread_index_ops() - before,
        1,
        "the second thread was not tried"
    );
}

#[test]
fn a_reply_pass_that_stops_says_how_many_threads_it_had_indexed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    add_thread(&mut store, &conn, "m", "a", "plain", &["a zebra here"], 1);
    add_thread(&mut store, &conn, "m", "b", "plain", &["boom here"], 2);
    add_thread(&mut store, &conn, "m", "c", "plain", &["another zebra"], 3);
    index_that_rejects_boom(dir.path());
    let cancel = Arc::new(AtomicBool::new(false));
    let error = store
        .refresh_thread_replies(&conn, "m", &cancel)
        .expect_err("the second thread cannot be written");
    assert_eq!(error.indexed, 1, "the first thread was indexed");
    let found = page(
        &store,
        &conn,
        "m",
        "zebra",
        &ThreadFilter::default(),
        None,
        10,
    );
    assert_eq!(ids(&found), vec!["a"], "what was indexed can be found");
}

#[test]
fn the_global_search_keeps_the_reply_docs_of_threads() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("keep.db");
    let index = index::Index::open(&database, Arc::new(AtomicBool::new(false))).unwrap();
    let message = |text: &str| index::Message {
        row_ix: 0,
        role: "assistant".into(),
        text: text.into(),
    };
    let thread_doc = index::Doc {
        fingerprint: "a".into(),
        mono_id: Some("m".into()),
        thread_id: Some("t1".into()),
        ..index::Doc::default()
    };
    index
        .replace("thread-session", &thread_doc, &[message("zebra")])
        .unwrap();
    index
        .replace("other", &index::Doc::default(), &[message("zebra")])
        .unwrap();
    index.retain(&std::collections::HashSet::new()).unwrap();
    let left: Vec<String> = index.docs().unwrap().into_keys().collect();
    assert_eq!(left, vec!["thread-session".to_owned()]);
}

fn doc_sessions(dir: &std::path::Path) -> Vec<String> {
    let index =
        index::Index::open(&dir.join("threads.db"), Arc::new(AtomicBool::new(false))).unwrap();
    let mut left: Vec<String> = index.docs().unwrap().into_keys().collect();
    left.sort();
    left
}

#[test]
fn the_reply_pass_drops_the_docs_of_threads_that_have_no_row_any_more() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    let kept = add_thread(&mut store, &conn, "m", "a", "plain", &["a zebra here"], 1);
    let gone = add_thread(&mut store, &conn, "m", "b", "plain", &["a zebra there"], 2);
    let other = add_thread(&mut store, &conn, "n", "c", "plain", &["a zebra too"], 3);
    assert_eq!(pass(&store, &conn, "m") + pass(&store, &conn, "n"), 3);
    threads::delete(&conn, "b").unwrap();
    threads::delete(&conn, "c").unwrap();
    // Only the pass of the Mono that lost the thread looks at that Mono's docs.
    assert_eq!(pass(&store, &conn, "m"), 0);
    let mut want = vec![kept.to_string(), other.to_string()];
    want.sort();
    assert_eq!(doc_sessions(dir.path()), want);
    assert!(!want.contains(&gone.to_string()));
}

#[test]
fn replies_of_a_mono_that_is_not_in_the_roster_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    let kept = add_thread(&mut store, &conn, "m", "a", "plain", &["a zebra here"], 1);
    add_thread(
        &mut store,
        &conn,
        "dead",
        "b",
        "plain",
        &["a zebra there"],
        2,
    );
    add_thread(&mut store, &conn, "dead", "c", "plain", &["a zebra too"], 3);
    assert_eq!(pass(&store, &conn, "m") + pass(&store, &conn, "dead"), 3);
    assert_eq!(
        store.drop_replies_of_unknown_monos(&["m".to_owned()]),
        Ok(2)
    );
    assert_eq!(doc_sessions(dir.path()), vec![kept.to_string()]);
    assert_eq!(
        store.drop_replies_of_unknown_monos(&["m".to_owned()]),
        Ok(0)
    );
}

#[test]
fn forgetting_a_threads_replies_removes_its_doc_and_rows_only() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    let keep = add_thread(&mut store, &conn, "m", "a", "plain", &["a zebra here"], 1);
    let drop = add_thread(&mut store, &conn, "m", "b", "plain", &["a zebra there"], 2);
    assert_eq!(pass(&store, &conn, "m"), 2);
    store.forget_thread_replies(&[drop.to_string()]).unwrap();
    assert_eq!(doc_sessions(dir.path()), vec![keep.to_string()]);
    let found = page(
        &store,
        &conn,
        "m",
        "zebra",
        &ThreadFilter::default(),
        None,
        10,
    );
    assert_eq!(
        ids(&found),
        vec!["a"],
        "the reply rows of the deleted thread are gone"
    );
    store
        .forget_thread_replies(&["unknown".to_owned()])
        .unwrap();
}

#[test]
fn thread_search_work_depends_on_the_matches_not_on_the_number_of_threads() {
    use crate::mono::threads::find_rows_loaded as rows_loaded;
    use crate::mono::threads::find_statement_work as statement_work;
    use crate::store::thread_index_ops as index_ops;
    // Four threads of the Mono "m" match in every store. The others: threads of "m" that do not
    // match, threads of another Mono that match, both, none.
    let mut costs = Vec::new();
    for (unrelated, foreign) in [(0usize, 0usize), (36, 0), (0, 6), (36, 6)] {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, conn) = thread_store(dir.path());
        let mut add = |mono: &str, n: usize, reply: &str| {
            add_thread(
                &mut store,
                &conn,
                mono,
                &format!("{mono}{n:03}"),
                "root",
                &[reply],
                n as u64,
            );
        };
        (0..4).for_each(|n| add("m", n, "a zebra reply"));
        (0..unrelated).for_each(|n| add("m", 100 + n, "an unrelated reply"));
        (0..foreign).for_each(|n| add("other", n, "a zebra reply"));
        assert_eq!(
            pass(&store, &conn, "m") + pass(&store, &conn, "other"),
            4 + unrelated + foreign
        );
        let (ops, rows) = (index_ops(), rows_loaded());
        let found = page(
            &store,
            &conn,
            "m",
            "zebra",
            &ThreadFilter::default(),
            None,
            3,
        );
        assert_eq!(found.hits.len(), 3);
        assert!(found.hits.iter().all(|hit| hit.thread.mono_id == "m"));
        costs.push((index_ops() - ops, rows_loaded() - rows, statement_work()));
    }
    for (ops, rows, _) in &costs {
        assert_eq!(*ops, 0, "a search runs no per-thread index op: {costs:?}");
        assert_eq!(*rows, 4, "the page plus one row: {costs:?}");
    }
    // Threads of the Mono that do not match cost nothing: no scan of the Mono's threads.
    assert_eq!(costs[1].2, costs[0].2, "{costs:?}");
    // A match of another Mono is read by the full-text lookup and dropped by the Mono check:
    // a small fixed cost per such match, never a scan.
    let per_foreign_match = (costs[2].2 .1 - costs[0].2 .1) / 6;
    assert!(per_foreign_match <= 20, "{costs:?}");
    assert_eq!(costs[3].2, costs[2].2, "{costs:?}");
}

#[test]
fn a_new_reply_is_found_after_it_is_indexed_not_by_the_search() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, conn) = thread_store(dir.path());
    let session = add_thread(&mut store, &conn, "m", "t1", "root", &["old text"], 1);
    add_thread(&mut store, &conn, "m", "t2", "root", &["other"], 2);
    pass(&store, &conn, "m");
    store
        .write_rows(
            session,
            2,
            &[row("assistant", "A brand new zebra reply", true)],
        )
        .unwrap();
    let all = ThreadFilter::default();
    assert!(
        ids(&page(&store, &conn, "m", "ZEBRA", &all, None, 10)).is_empty(),
        "the search does not index"
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let before = crate::store::thread_index_ops();
    assert!(store
        .index_thread_replies("m", "t1", session, &cancel)
        .unwrap());
    assert_eq!(
        crate::store::thread_index_ops() - before,
        1,
        "one thread, one op"
    );
    let found = page(&store, &conn, "m", "ZEBRA", &all, None, 10);
    assert_eq!(ids(&found), vec!["t1"]);
    assert_eq!(found.hits[0].excerpt.as_ref().map(|e| e.1), Some(2));
    assert!(
        !store
            .index_thread_replies("m", "t1", session, &cancel)
            .unwrap(),
        "unchanged"
    );
}

#[test]
fn thread_search_of_an_in_memory_store_searches_the_root_posts_only() {
    use crate::mono::threads::{self as threads, MonoThread, ThreadSource, ThreadStatus};
    let store = Store::open_monocode(std::path::Path::new(":memory:")).unwrap();
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    threads::ensure_schema(&conn).unwrap();
    for (id, text, status) in [
        ("a", "a zebra in the root", ThreadStatus::Done),
        ("b", "no match here", ThreadStatus::Done),
        ("c", "another zebra", ThreadStatus::Failed),
    ] {
        let mut thread = MonoThread::new("m", ThreadSource::You, "You", text, status, 1);
        thread.id = id.into();
        threads::insert(&conn, &thread).unwrap();
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let all = ThreadFilter::default();
    let search = |filter: &ThreadFilter, after| {
        store
            .thread_search_page(
                &conn,
                std::path::Path::new(":memory:"),
                "m",
                "ZEBRA",
                filter,
                after,
                5,
                &cancel,
            )
            .unwrap()
    };
    let found = search(&all, None);
    let mut found_ids = ids(&found);
    found_ids.sort();
    assert_eq!(found_ids, vec!["a", "c"]);
    assert!(found.next.is_none());
    assert!(found.hits.iter().all(|hit| hit.excerpt.is_none()));
    let failed = ThreadFilter {
        status: Some(ThreadStatus::Failed),
        ..Default::default()
    };
    assert_eq!(ids(&search(&failed, None)), vec!["c"]);
    let cursor = crate::mono::threads::HitCursor {
        seen: vec!["a".into()],
    };
    assert!(search(&all, Some(&cursor)).hits.is_empty());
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
