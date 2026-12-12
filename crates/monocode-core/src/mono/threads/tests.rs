use super::*;
use crate::mono::{peers::PeerMessage, ChatType, Launch, Message, Mono};
use crate::store::Store;

fn conn() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    conn
}
fn thread(mono: &str, id: &str, at: u64) -> MonoThread {
    let mut t = MonoThread::new(
        mono,
        ThreadSource::You,
        "You",
        &format!("topic {id}"),
        ThreadStatus::Done,
        at,
    );
    t.id = id.into();
    t
}
fn plan(conn: &Connection, query: &str, values: Vec<Value>) -> String {
    let mut stmt = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {query}"))
        .unwrap();
    stmt.query_map(params_from_iter(values), |r| r.get::<_, String>(3))
        .unwrap()
        .map(|r| r.unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}
fn fts_count(conn: &Connection, word: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM mono_threads_fts WHERE mono_threads_fts MATCH ?1",
        [format!("\"{word}\"")],
        |r| r.get(0),
    )
    .unwrap()
}
fn tables(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE name LIKE 'mono_threads%' ORDER BY name")
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}
#[test]
fn schema_is_created_on_a_fresh_store_and_opening_twice_is_a_no_op() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.sqlite");
    let first = {
        let _store = Store::open(&path).unwrap();
        tables(&Connection::open(&path).unwrap())
    };
    let _again = Store::open(&path).unwrap();
    let second = tables(&Connection::open(&path).unwrap());
    assert_eq!(first, second);
    for name in [
        "mono_threads",
        "mono_threads_activity",
        "mono_threads_status",
        "mono_threads_unread",
        "mono_threads_session",
        "mono_threads_single",
        "mono_threads_fts",
        "mono_threads_fts_insert",
        "mono_threads_fts_delete",
        "mono_threads_fts_update",
    ] {
        assert!(first.iter().any(|n| n == name), "missing {name}: {first:?}");
    }
}

#[test]
fn schema_is_created_on_the_shared_mode_settings_database() {
    // The shared mode runs the same constant on its settings database (`store/shared/settings.rs`),
    // a database that has its own `settings` table and no `native_*` tables.
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);")
        .unwrap();
    conn.execute_batch(MONO_THREADS_TABLE).unwrap();
    conn.execute_batch(MONO_THREADS_TABLE).unwrap();
    insert(&conn, &thread("m", "a", 1)).unwrap();
    assert_eq!(fts_count(&conn, "topic"), 1);
}

#[test]
fn fts_stays_in_sync_on_insert_update_and_delete() {
    let conn = conn();
    insert(&conn, &thread("m", "a", 1)).unwrap();
    assert_eq!(fts_count(&conn, "topic a"), 1);
    set_excerpt(&conn, "a", "release notes").unwrap();
    assert_eq!(fts_count(&conn, "topic a"), 0);
    assert_eq!(fts_count(&conn, "release"), 1);
    // A status change is not an excerpt change and leaves the index alone.
    set_status(&conn, "a", ThreadStatus::Failed, 9).unwrap();
    assert_eq!(fts_count(&conn, "release"), 1);
    delete(&conn, "a").unwrap();
    assert_eq!(fts_count(&conn, "release"), 0);
    conn.execute(
        "INSERT INTO mono_threads_fts(mono_threads_fts) VALUES('integrity-check')",
        [],
    )
    .unwrap();
}

#[test]
fn search_is_case_insensitive_per_mono_and_handles_short_and_quoted_text() {
    let conn = conn();
    let mut a = thread("m", "a", 1);
    a.root_excerpt = "Deploy the Release tonight".into();
    let mut b = thread("other", "b", 2);
    b.root_excerpt = "release elsewhere".into();
    let mut c = thread("m", "c", 3);
    c.root_excerpt = "say \"hi\" 100% now".into();
    for t in [&a, &b, &c] {
        insert(&conn, t).unwrap();
    }
    let ids = |text: &str| -> Vec<String> {
        search(&conn, "m", text, 10)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect()
    };
    assert_eq!(ids("RELEASE"), vec!["a"]);
    assert_eq!(ids("\"hi\""), vec!["c"]);
    assert_eq!(ids("hi"), vec!["c"]);
    assert_eq!(ids("%"), vec!["c"]);
    assert_eq!(ids("nothing here"), Vec::<String>::new());
    assert_eq!(ids("  "), Vec::<String>::new());
}

#[test]
fn keyset_paging_has_no_duplicates_or_gaps_with_equal_timestamps() {
    let conn = conn();
    // 250 rows over only three distinct timestamps.
    for i in 0..250u64 {
        insert(&conn, &thread("m", &format!("t{i:03}"), 1000 + i % 3)).unwrap();
    }
    insert(&conn, &thread("other", "x", 1000)).unwrap();
    let mut seen = Vec::new();
    let mut cursor = None;
    let mut sizes = Vec::new();
    loop {
        let page = page(&conn, "m", &ThreadFilter::default(), cursor.as_ref()).unwrap();
        sizes.push(page.threads.len());
        seen.extend(page.threads.iter().map(|t| t.id.clone()));
        match page.next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(sizes, vec![100, 100, 50]);
    assert_eq!(seen.len(), 250);
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 250, "duplicates or gaps");
    // Newest first, ties by id ascending: the whole order is checkable.
    let mut expected: Vec<(u64, String)> = (0..250u64)
        .map(|i| (1000 + i % 3, format!("t{i:03}")))
        .collect();
    expected.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    assert_eq!(
        seen,
        expected.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
    );
}

#[test]
fn page_filters_combine_with_the_cursor() {
    let conn = conn();
    for i in 0..30u64 {
        let mut t = thread("m", &format!("t{i:02}"), i);
        t.status = if i % 2 == 0 {
            ThreadStatus::Running
        } else {
            ThreadStatus::Done
        };
        t.unread = i % 3 == 0;
        t.source = if i % 5 == 0 {
            ThreadSource::Habit
        } else {
            ThreadSource::You
        };
        insert(&conn, &t).unwrap();
    }
    let all = |filter: ThreadFilter| page(&conn, "m", &filter, None).unwrap().threads;
    let running = all(ThreadFilter {
        status: Some(ThreadStatus::Running),
        ..Default::default()
    });
    assert_eq!(running.len(), 15);
    assert!(running.iter().all(|t| t.status == ThreadStatus::Running));
    let unread_habit = all(ThreadFilter {
        unread_only: true,
        source: Some(ThreadSource::Habit),
        ..Default::default()
    });
    assert_eq!(
        unread_habit
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec!["t15", "t00"]
    );
    let after = ThreadCursor {
        last_activity_at: 15,
        id: "t15".into(),
    };
    let rest = page(
        &conn,
        "m",
        &ThreadFilter {
            unread_only: true,
            source: Some(ThreadSource::Habit),
            ..Default::default()
        },
        Some(&after),
    )
    .unwrap();
    assert_eq!(rest.threads.len(), 1);
    assert_eq!(rest.threads[0].id, "t00");
}

fn brute_force(conn: &Connection, mono: &str) -> ThreadCounts {
    let all = {
        let mut out = Vec::new();
        let mut cursor = None;
        loop {
            let p = page(conn, mono, &ThreadFilter::default(), cursor.as_ref()).unwrap();
            out.extend(p.threads);
            match p.next {
                Some(n) => cursor = Some(n),
                None => break out,
            }
        }
    };
    let n = |f: &dyn Fn(&MonoThread) -> bool| all.iter().filter(|t| f(t)).count() as u64;
    ThreadCounts {
        running: n(&|t| t.status == ThreadStatus::Running),
        needs_input: n(&|t| t.status == ThreadStatus::NeedsInput),
        unread: n(&|t| t.unread),
        failed: n(&|t| t.status == ThreadStatus::Failed),
        limited: n(&|t| t.status == ThreadStatus::Limit),
    }
}

#[test]
fn counts_match_a_brute_force_count() {
    let conn = conn();
    let statuses = [
        ThreadStatus::Running,
        ThreadStatus::NeedsInput,
        ThreadStatus::Failed,
        ThreadStatus::Limit,
        ThreadStatus::Done,
        ThreadStatus::Quiet,
    ];
    for i in 0..137u64 {
        let mut t = thread("m", &format!("t{i:03}"), i);
        t.status = statuses[(i as usize * 7) % statuses.len()];
        t.unread = i % 4 == 0;
        insert(&conn, &t).unwrap();
    }
    insert(&conn, &thread("other", "o", 1)).unwrap();
    let counted = counts(&conn, "m").unwrap();
    assert_eq!(counted, brute_force(&conn, "m"));
    assert!(counted.running > 0 && counted.needs_input > 0 && counted.failed > 0);
    assert_eq!(counts(&conn, "none").unwrap(), ThreadCounts::default());
    // Changes show up in the next count.
    set_status(&conn, "t000", ThreadStatus::Failed, 500).unwrap();
    mark_seen(&conn, "t000", 4).unwrap();
    assert_eq!(counts(&conn, "m").unwrap(), brute_force(&conn, "m"));
}

#[test]
fn updates_change_only_what_they_name() {
    let conn = conn();
    insert(&conn, &thread("m", "a", 10)).unwrap();
    assert!(record_reply(&conn, "a", 20, true).unwrap());
    let t = get(&conn, "a").unwrap().unwrap();
    assert_eq!((t.reply_count, t.last_activity_at, t.unread), (1, 20, true));
    assert!(record_reply(&conn, "a", 30, false).unwrap());
    let t = get(&conn, "a").unwrap().unwrap();
    assert_eq!((t.reply_count, t.last_activity_at, t.unread), (2, 30, true));
    assert!(mark_seen(&conn, "a", 7).unwrap());
    let t = get(&conn, "a").unwrap().unwrap();
    assert_eq!((t.unread, t.seen_rows), (false, 7));
    assert!(set_session(&conn, "a", Some(42)).unwrap());
    assert_eq!(by_session(&conn, 42).unwrap().unwrap().id, "a");
    assert!(by_session(&conn, 43).unwrap().is_none());
    // A session belongs to one thread.
    insert(&conn, &thread("m", "b", 1)).unwrap();
    assert!(set_session(&conn, "b", Some(42)).is_err());
    assert!(!set_status(&conn, "missing", ThreadStatus::Done, 1).unwrap());
}

#[test]
fn startup_turns_running_rows_into_done() {
    let conn = conn();
    for (id, status) in [
        ("r1", ThreadStatus::Running),
        ("r2", ThreadStatus::Running),
        ("n", ThreadStatus::NeedsInput),
        ("f", ThreadStatus::Failed),
    ] {
        let mut t = thread("m", id, 5);
        t.status = status;
        insert(&conn, &t).unwrap();
    }
    assert_eq!(reset_running(&conn).unwrap(), 2);
    let status = |id: &str| get(&conn, id).unwrap().unwrap().status;
    assert_eq!(status("r1"), ThreadStatus::Done);
    assert_eq!(status("r2"), ThreadStatus::Done);
    assert_eq!(status("n"), ThreadStatus::NeedsInput);
    assert_eq!(status("f"), ThreadStatus::Failed);
    assert_eq!(reset_running(&conn).unwrap(), 0);
}

fn plan_has_no_table_scan(plan: &str) {
    assert!(
        !plan
            .lines()
            .any(|l| l.trim_start().starts_with("SCAN mono_threads") && !l.contains("INDEX")),
        "full table scan in plan:\n{plan}"
    );
}

fn assert_plans(conn: &Connection) {
    let page_plan = |filter: &ThreadFilter, after: Option<&ThreadCursor>| {
        let (query, values) = page_query("m", filter, after);
        plan(conn, &query, values)
    };
    let first = page_plan(&ThreadFilter::default(), None);
    assert!(first.contains("mono_threads_activity"), "{first}");
    assert!(
        !first.contains("TEMP B-TREE"),
        "page needs a sort:\n{first}"
    );
    assert_plan_searches(&first);
    let cursor = ThreadCursor {
        last_activity_at: 50,
        id: "t5".into(),
    };
    let next = page_plan(&ThreadFilter::default(), Some(&cursor));
    assert!(next.contains("mono_threads_activity"), "{next}");
    assert!(!next.contains("TEMP B-TREE"), "{next}");
    assert_plan_searches(&next);
    for filter in [
        ThreadFilter {
            status: Some(ThreadStatus::Running),
            ..Default::default()
        },
        ThreadFilter {
            unread_only: true,
            ..Default::default()
        },
        ThreadFilter {
            source: Some(ThreadSource::Habit),
            ..Default::default()
        },
    ] {
        let filtered = page_plan(&filter, Some(&cursor));
        assert!(filtered.contains("mono_threads_"), "{filtered}");
        assert_plan_searches(&filtered);
    }
    let by_status = plan(conn, COUNT_BY_STATUS, vec![Value::from("m".to_owned())]);
    assert!(
        by_status.contains("COVERING INDEX mono_threads_status"),
        "{by_status}"
    );
    plan_has_no_table_scan(&by_status);
    let unread = plan(conn, COUNT_UNREAD, vec![Value::from("m".to_owned())]);
    assert!(
        unread.contains("COVERING INDEX mono_threads_unread"),
        "{unread}"
    );
    let session = plan(conn, BY_SESSION, vec![Value::from(5i64)]);
    assert!(session.contains("mono_threads_session"), "{session}");
    plan_has_no_table_scan(&session);
    let search_plan = plan(
        conn,
        SEARCH,
        vec![
            Value::from("\"abc\"".to_owned()),
            Value::from("m".to_owned()),
            Value::from(10i64),
        ],
    );
    assert!(search_plan.contains("VIRTUAL TABLE INDEX"), "{search_plan}");
    plan_has_no_table_scan(&search_plan);
}
/// Every line that reads `mono_threads` is a `SEARCH` (index lookup), never a `SCAN`.
fn assert_plan_searches(plan: &str) {
    assert!(
        plan.lines()
            .filter(|l| l.contains("mono_threads"))
            .all(|l| !l.trim_start().starts_with("SCAN") || l.contains("INDEX")),
        "full scan in plan:\n{plan}"
    );
    assert!(plan.contains("SEARCH"), "no index search in plan:\n{plan}");
}

#[test]
fn query_plans_use_the_indexes() {
    let conn = conn();
    for i in 0..500u64 {
        let mut t = thread("m", &format!("t{i}"), i);
        t.session_id = Some(i as i64);
        t.unread = i % 7 == 0;
        insert(&conn, &t).unwrap();
    }
    conn.execute_batch("ANALYZE").unwrap();
    assert_plans(&conn);
}

#[test]
fn a_hundred_thousand_threads_page_count_and_search_correctly_through_the_indexes() {
    let mut conn = conn();
    let tx = conn.transaction().unwrap();
    {
        let mut stmt = tx
            .prepare(&format!(
                "INSERT INTO mono_threads({COLUMNS}) VALUES(?1,'m',?2,NULL,'You',?3,NULL,?4,0,?5,?6,0,?7,?5)"
            ))
            .unwrap();
        for i in 0..100_000u64 {
            let status = match i % 10 {
                0 => ThreadStatus::Running,
                1 => ThreadStatus::NeedsInput,
                2 => ThreadStatus::Failed,
                _ => ThreadStatus::Done,
            };
            let source = if i % 4 == 0 { "habit" } else { "you" };
            // Many equal timestamps: ten rows share each one.
            let at = (i / 10) as i64;
            stmt.execute(params![
                format!("t{i:06}"),
                source,
                format!("row number {i} needle{}", i % 1000),
                status.as_str(),
                at,
                (i % 50 == 0) as i64,
                i as i64,
            ])
            .unwrap();
        }
    }
    tx.commit().unwrap();
    conn.execute_batch("ANALYZE").unwrap();

    let counted = counts(&conn, "m").unwrap();
    assert_eq!(
        counted,
        ThreadCounts {
            running: 10_000,
            needs_input: 10_000,
            unread: 2_000,
            failed: 10_000,
            limited: 0,
        }
    );
    let mut cursor = None;
    let mut collected = Vec::new();
    for _ in 0..30 {
        let page = page(&conn, "m", &ThreadFilter::default(), cursor.as_ref()).unwrap();
        assert_eq!(page.threads.len(), PAGE_SIZE);
        collected.extend(page.threads.iter().map(|t| t.id.clone()));
        cursor = page.next;
    }
    let mut unique = collected.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 3000);
    // Newest first: the first ten ids are the highest timestamp, by id ascending.
    assert_eq!(collected[0], "t099990");
    assert_eq!(collected[9], "t099999");
    assert_eq!(collected[10], "t099980");
    let hits = search(&conn, "m", "NEEDLE123", 5000).unwrap();
    assert_eq!(hits.len(), 100);
    assert!(hits
        .iter()
        .all(|t| t.id[1..].parse::<u64>().unwrap() % 1000 == 123));
    assert_eq!(by_session(&conn, 77_777).unwrap().unwrap().id, "t077777");
    assert_plans(&conn);
}

fn mono_of(id: &str, chat_type: ChatType, session: Option<i64>, seen: usize) -> Mono {
    Mono {
        id: id.into(),
        chat_type,
        session_id: session,
        seen_rows: seen,
        ..Default::default()
    }
}
fn rows_of(conn: &Connection, mono: &str) -> Vec<MonoThread> {
    page(conn, mono, &ThreadFilter::default(), None)
        .unwrap()
        .threads
}

#[test]
fn a_single_mono_gets_one_single_row_with_its_session_and_seen_rows() {
    let conn = conn();
    let mono = mono_of("m1", ChatType::Single, Some(7), 3);
    assert!(ensure_single(&conn, &mono, 5000).unwrap());
    let rows = rows_of(&conn, "m1");
    assert_eq!(rows.len(), 1);
    let t = &rows[0];
    assert_eq!(t.source, ThreadSource::Single);
    assert_eq!((t.session_id, t.seen_rows), (Some(7), 3));
    assert_eq!(t.status, ThreadStatus::Done);
    assert_eq!(single_of(&conn, "m1").unwrap().unwrap().id, t.id);
    assert_eq!(by_session(&conn, 7).unwrap().unwrap().id, t.id);
}

#[test]
fn the_migration_run_twice_changes_nothing() {
    let conn = conn();
    let mono = mono_of("m1", ChatType::Single, Some(7), 3);
    assert!(ensure_single(&conn, &mono, 100).unwrap());
    let before = rows_of(&conn, "m1");
    assert!(!ensure_single(&conn, &mono, 999).unwrap());
    assert_eq!(rows_of(&conn, "m1"), before);
    // The unique index also refuses a second single row by any other path.
    let mut dup = thread("m1", "dup", 1);
    dup.source = ThreadSource::Single;
    assert!(insert(&conn, &dup).is_err());
}

#[test]
fn a_single_mono_without_a_session_gets_a_row_with_no_session() {
    let conn = conn();
    let mono = mono_of("m1", ChatType::Single, None, 0);
    assert!(ensure_single(&conn, &mono, 100).unwrap());
    let t = single_of(&conn, "m1").unwrap().unwrap();
    assert_eq!(t.session_id, None);
    // When the session is created later the row is filled in (what `ensure_chat` does).
    assert!(set_session(&conn, &t.id, Some(9)).unwrap());
    assert_eq!(single_of(&conn, "m1").unwrap().unwrap().session_id, Some(9));
}

#[test]
fn a_threads_mono_gets_no_row() {
    let conn = conn();
    let mono = mono_of("m1", ChatType::Threads, None, 0);
    assert!(!ensure_single(&conn, &mono, 100).unwrap());
    assert!(rows_of(&conn, "m1").is_empty());
}

#[test]
fn chat_type_reads_as_single_from_old_json_and_roundtrips() {
    let old: Mono = serde_json::from_str(r#"{"id":"abc","name":"Old"}"#).unwrap();
    assert_eq!(old.chat_type, ChatType::Single);
    let threads = Mono {
        chat_type: ChatType::Threads,
        ..Default::default()
    };
    let text = serde_json::to_string(&threads).unwrap();
    assert!(text.contains(r#""chatType":"threads""#), "{text}");
    let back: Mono = serde_json::from_str(&text).unwrap();
    assert_eq!(back.chat_type, ChatType::Threads);
}

#[test]
fn a_created_mono_is_single() {
    let mut roster = crate::mono::Roster::default();
    assert_eq!(roster.create(vec![]).chat_type, ChatType::Single);
}

#[test]
fn roster_load_gives_single_monos_a_row_once_and_resets_running_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.sqlite");
    let store = Store::open(&path).unwrap();
    let mut roster = crate::mono::Roster::default();
    let single = roster.create(vec![]).id.clone();
    let threads = roster.create(vec![]).id.clone();
    roster.get_mut(&single).unwrap().session_id = Some(11);
    roster.get_mut(&single).unwrap().seen_rows = 2;
    roster.get_mut(&threads).unwrap().chat_type = ChatType::Threads;
    roster.save(&store).unwrap();

    crate::mono::Roster::load(&store).unwrap();
    let conn = open(&store).unwrap();
    let row = single_of(&conn, &single).unwrap().unwrap();
    assert_eq!((row.session_id, row.seen_rows), (Some(11), 2));
    assert!(rows_of(&conn, &threads).is_empty());

    set_status(&conn, &row.id, ThreadStatus::Running, 5).unwrap();
    crate::mono::Roster::load(&store).unwrap();
    assert_eq!(rows_of(&conn, &single).len(), 1);
    assert_eq!(
        get(&conn, &row.id).unwrap().unwrap().status,
        ThreadStatus::Done
    );
}

#[test]
fn old_json_without_the_thread_fields_reads_as_none() {
    let message: Message = serde_json::from_str(r#"{"id":"m","text":"hi","sentAt":null}"#).unwrap();
    assert_eq!(message.thread, None);
    let launch: Launch = serde_json::from_str(
        r#"{"sessionId":1,"cwd":"/","title":"t","harness":"claude","model":null,
            "originTurn":0,"notifyOnComplete":false}"#,
    )
    .unwrap();
    assert_eq!(launch.thread, None);
    let peer: PeerMessage =
        serde_json::from_str(r#"{"messageId":"a","from":"b","depth":1,"notifyOnReply":true}"#)
            .unwrap();
    assert_eq!((&peer.reply_thread, &peer.target_thread), (&None, &None));
    // Unset fields stay out of the saved JSON, so an older build reads what a new one wrote.
    let text = serde_json::to_string(&message).unwrap();
    assert!(!text.contains("thread"), "{text}");
    let text = serde_json::to_string(&peer).unwrap();
    assert!(!text.contains("Thread"), "{text}");
    let set = Message {
        thread: Some("t1".into()),
        ..message
    };
    let back: Message = serde_json::from_str(&serde_json::to_string(&set).unwrap()).unwrap();
    assert_eq!(back.thread.as_deref(), Some("t1"));
}

#[test]
fn a_session_claimed_by_another_row_gives_the_single_row_no_session() {
    let conn = conn();
    let mut other = thread("other", "o", 1);
    other.session_id = Some(7);
    insert(&conn, &other).unwrap();
    let mono = mono_of("m1", ChatType::Single, Some(7), 3);
    assert!(ensure_single(&conn, &mono, 100).unwrap());
    let t = single_of(&conn, "m1").unwrap().unwrap();
    assert_eq!((t.session_id, t.seen_rows), (None, 3));
    assert_eq!(by_session(&conn, 7).unwrap().unwrap().id, "o");
}

#[test]
fn an_existing_single_row_follows_the_mono_session() {
    let conn = conn();
    assert!(ensure_single(&conn, &mono_of("m1", ChatType::Single, Some(7), 3), 100).unwrap());
    let moved = mono_of("m1", ChatType::Single, Some(8), 2);
    assert!(!ensure_single(&conn, &moved, 200).unwrap());
    let t = single_of(&conn, "m1").unwrap().unwrap();
    assert_eq!((t.session_id, t.seen_rows), (Some(8), 2));
    // A session owned by another row is an error-free no-op, never a failed start.
    let mut other = thread("other", "o", 1);
    other.session_id = Some(9);
    insert(&conn, &other).unwrap();
    assert!(!ensure_single(&conn, &mono_of("m1", ChatType::Single, Some(9), 2), 300).unwrap());
    assert_eq!(single_of(&conn, "m1").unwrap().unwrap().session_id, Some(8));
}

#[test]
fn a_single_session_and_a_thread_session_resolve_to_their_mono_and_an_unknown_one_does_not() {
    let conn = conn();
    let roster = crate::mono::Roster {
        monos: vec![
            mono_of("single", ChatType::Single, Some(5), 0),
            mono_of("multi", ChatType::Threads, None, 0),
        ],
        ..Default::default()
    };
    let mut t = thread("multi", "t1", 1);
    t.session_id = Some(6);
    insert(&conn, &t).unwrap();
    let id = |s| mono_of_thread_session(&conn, &roster, s).map(|m| m.id.clone());
    assert_eq!(id(5).as_deref(), Some("single"));
    assert_eq!(id(6).as_deref(), Some("multi"));
    assert_eq!(id(99), None);
    // The caller's in-memory lookup is consulted without the index.
    let by_map = roster.of_thread_session(7, |s| (s == 7).then(|| "multi".to_string()));
    assert_eq!(by_map.map(|m| m.id.as_str()), Some("multi"));
    // A row that names a Mono the roster no longer has resolves to nothing.
    let mut orphan = thread("gone", "t2", 1);
    orphan.session_id = Some(8);
    insert(&conn, &orphan).unwrap();
    assert_eq!(id(8), None);
}

#[test]
fn only_a_busy_or_locked_database_is_transient() {
    let failure = |code| rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
    assert!(is_transient(&failure(rusqlite::ffi::SQLITE_BUSY)));
    assert!(is_transient(&failure(rusqlite::ffi::SQLITE_LOCKED)));
    assert!(!is_transient(&failure(rusqlite::ffi::SQLITE_CONSTRAINT)));
    assert!(!is_transient(&rusqlite::Error::QueryReturnedNoRows));
    // The message a store function returns carries the verdict.
    let busy = sql::<()>(Err(failure(rusqlite::ffi::SQLITE_BUSY))).unwrap_err();
    let constraint = sql::<()>(Err(failure(rusqlite::ffi::SQLITE_CONSTRAINT))).unwrap_err();
    assert!(is_transient_message(&busy));
    assert!(!is_transient_message(&constraint));
}

#[test]
fn a_usage_limit_is_counted_apart_from_a_question() {
    let c = conn();
    for (id, status) in [
        ("a", ThreadStatus::Limit),
        ("b", ThreadStatus::NeedsInput),
        ("c", ThreadStatus::Failed),
    ] {
        let mut t = thread("m", id, 1);
        t.status = status;
        insert(&c, &t).unwrap();
    }
    let counts = counts(&c, "m").unwrap();
    assert_eq!(
        (counts.limited, counts.needs_input, counts.failed),
        (1, 1, 1)
    );
    assert_eq!(ThreadStatus::parse("limit"), Some(ThreadStatus::Limit));
    assert_eq!(ThreadStatus::Limit.as_str(), "limit");
}

#[test]
fn the_seed_of_a_report_names_its_author_and_run() {
    let at = |ms: u64| format!("t{}", ms / 60_000);
    let habit = RunInfo {
        started_ms: 20 * 60_000,
        finished_ms: 32 * 60_000,
        schedule: Some("every 8h".into()),
        run_number: None,
    };
    assert_eq!(
        habit.describe(ThreadSource::Habit, at),
        "Ran t20 (every 8h), took 12 min"
    );
    let workflow = RunInfo {
        started_ms: 14 * 60_000,
        finished_ms: 72 * 60_000,
        schedule: None,
        run_number: Some(14),
    };
    assert_eq!(
        workflow.describe(ThreadSource::Workflow, at),
        "Run #14 finished t72 (started t14)"
    );
    let quick = RunInfo {
        started_ms: 0,
        finished_ms: 5_000,
        ..RunInfo::default()
    };
    assert_eq!(
        quick.describe(ThreadSource::Heartbeat, at),
        "Ran t0, took 5 s"
    );

    let mut row = thread("m", "r", 1);
    row.source = ThreadSource::Habit;
    row.author = "Habit \u{b7} Review PRs".into();
    row.root_body = Some(
        RootBody {
            text: "Three PRs are open.".into(),
            run: Some(habit),
            cards: vec!["{\"id\":\"c\"}".into()],
        }
        .to_json(),
    );
    let (seed, cards) = row.seed().unwrap();
    assert!(
        seed.starts_with("[Report] Habit \u{b7} Review PRs \u{b7} Ran "),
        "{seed}"
    );
    assert!(seed.contains("(every 8h), took 12 min"), "{seed}");
    assert!(seed.ends_with("Three PRs are open."), "{seed}");
    assert_eq!(cards, vec!["{\"id\":\"c\"}".to_string()]);
}

#[test]
fn a_root_body_that_is_plain_text_is_the_report_itself() {
    assert_eq!(
        RootBody::parse("Just text"),
        RootBody {
            text: "Just text".into(),
            ..RootBody::default()
        }
    );
    let kept = RootBody {
        text: "T".into(),
        run: Some(RunInfo::default()),
        cards: Vec::new(),
    };
    assert_eq!(RootBody::parse(&kept.to_json()), kept);
    let mut row = thread("m", "p", 1);
    row.author = "Heartbeat".into();
    row.root_body = Some("Just text".into());
    assert_eq!(row.seed().unwrap().0, "[Report] Heartbeat\n\nJust text");
    row.root_body = None;
    assert_eq!(row.seed(), None);
}

#[test]
fn the_last_activity_of_a_mono_is_its_newest_thread() {
    let c = conn();
    assert_eq!(last_activity(&c, "m").unwrap(), 0);
    insert(&c, &thread("m", "a", 5)).unwrap();
    insert(&c, &thread("m", "b", 9)).unwrap();
    insert(&c, &thread("other", "c", 99)).unwrap();
    assert_eq!(last_activity(&c, "m").unwrap(), 9);
}

#[test]
fn a_run_filling_its_thread_replaces_the_root_and_marks_it_unread() {
    let c = conn();
    let mut row = thread("m", "a", 5);
    row.unread = false;
    insert(&c, &row).unwrap();
    let body = RootBody {
        text: "Final report".into(),
        ..RootBody::default()
    };
    assert!(set_root(&c, "a", &body.text, &body.to_json()).unwrap());
    let stored = get(&c, "a").unwrap().unwrap();
    assert_eq!(stored.root_excerpt, "Final report");
    assert!(stored.unread);
    assert_eq!(
        RootBody::parse(stored.root_body.as_deref().unwrap()).text,
        "Final report"
    );
    assert!(!set_root(&c, "missing", "x", "{}").unwrap());
}

#[test]
fn held_posts_round_trip_through_the_saved_mono() {
    let mut mono = crate::mono::Mono::default();
    mono.held_posts.push(HeldPost {
        thread: "t".into(),
        role: "mono-card".into(),
        text: "{}".into(),
        source: ThreadSource::Habit,
        author: "Habit \u{b7} Book".into(),
    });
    let back: crate::mono::Mono =
        serde_json::from_str(&serde_json::to_string(&mono).unwrap()).unwrap();
    assert_eq!(back.held_posts, mono.held_posts);
    let none = serde_json::to_string(&crate::mono::Mono::default()).unwrap();
    assert!(!none.contains("heldPosts"), "an empty list is not written");
}

fn reply(thread: &str, row: usize, rank: f64, text: &str) -> crate::search::index::ReplyRow {
    crate::search::index::ReplyRow {
        thread_id: thread.into(),
        row_ix: row,
        rank,
        text: text.into(),
    }
}

#[test]
fn root_search_combines_with_the_chip_and_from_filters() {
    let conn = conn();
    let mut rows = Vec::new();
    for (id, source, status, unread) in [
        ("a", ThreadSource::You, ThreadStatus::Running, false),
        ("b", ThreadSource::Habit, ThreadStatus::Running, true),
        ("c", ThreadSource::You, ThreadStatus::Done, true),
    ] {
        let mut t = thread("m", id, 1);
        t.root_excerpt = "Deploy the release".into();
        t.source = source;
        t.status = status;
        t.unread = unread;
        insert(&conn, &t).unwrap();
        rows.push(t);
    }
    let ids = |filter: ThreadFilter, text: &str| -> Vec<String> {
        let mut ids: Vec<String> = search_roots(&conn, "m", text, &filter, 50)
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(ids(ThreadFilter::default(), "RELEASE"), vec!["a", "b", "c"]);
    let running = ThreadFilter {
        status: Some(ThreadStatus::Running),
        ..Default::default()
    };
    assert_eq!(ids(running.clone(), "release"), vec!["a", "b"]);
    let both = ThreadFilter {
        source: Some(ThreadSource::You),
        ..running
    };
    assert_eq!(ids(both, "release"), vec!["a"]);
    let unread = ThreadFilter {
        unread_only: true,
        source: Some(ThreadSource::You),
        ..Default::default()
    };
    assert_eq!(ids(unread.clone(), "release"), vec!["c"]);
    // A short text takes the LIKE path with the same predicates.
    assert_eq!(ids(unread, "de"), vec!["c"]);
    assert_eq!(rows.len(), 3);
}

#[test]
fn merged_hits_rank_by_bm25_then_activity_page_without_gaps_and_carry_the_reply_row() {
    let conn = conn();
    // Four threads with equal activity times: the id breaks the tie.
    for (id, at) in [("a", 5), ("b", 5), ("c", 5), ("d", 9)] {
        let mut t = thread("m", id, at);
        t.root_excerpt = format!("root of {id}");
        insert(&conn, &t).unwrap();
    }
    let roots = vec![("a".to_owned(), -1.0), ("d".to_owned(), -1.0)];
    let replies = vec![
        reply("b", 7, -3.0, "a long text with the zebra inside it"),
        reply("b", 2, -3.0, "an earlier zebra"),
        reply("c", 4, -1.0, "zebra again"),
        reply("a", 9, -0.5, "weaker zebra"),
        reply("ghost", 1, -9.0, "thread was deleted"),
    ];
    let filter = ThreadFilter::default();
    let page = |skip, limit| {
        merge_hits(
            &conn,
            "m",
            "zebra",
            &filter,
            roots.clone(),
            replies.clone(),
            skip,
            limit,
        )
        .unwrap()
    };
    let all = page(0, 10);
    let order: Vec<&str> = all.hits.iter().map(|h| h.thread.id.as_str()).collect();
    // b is the best rank; a, c, d tie at -1 and go by activity (d is newest) then id.
    assert_eq!(order, vec!["b", "d", "a", "c"], "{order:?}");
    assert_eq!(all.next, None);
    let b = &all.hits[0];
    let (line, row) = b.excerpt.clone().unwrap();
    assert_eq!(row, 2, "the lowest row among equal ranks");
    assert!(line.contains("zebra"), "{line}");
    assert!(all.hits[1].excerpt.is_none(), "d matched only by its root");
    assert_eq!(all.hits[2].excerpt.as_ref().map(|e| e.1), Some(9));
    // Paging by two walks the same list with no gap or duplicate.
    let first = page(0, 2);
    assert_eq!(first.next, Some(2));
    let second = page(first.next.unwrap(), 2);
    assert_eq!(second.next, None);
    let walked: Vec<&str> = first
        .hits
        .iter()
        .chain(&second.hits)
        .map(|h| h.thread.id.as_str())
        .collect();
    assert_eq!(walked, order);
    // The filter drops threads that do not pass it.
    let mut c = get(&conn, "c").unwrap().unwrap();
    c.status = ThreadStatus::Failed;
    delete(&conn, "c").unwrap();
    insert(&conn, &c).unwrap();
    let failed = ThreadFilter {
        status: Some(ThreadStatus::Failed),
        ..Default::default()
    };
    let only = merge_hits(&conn, "m", "zebra", &failed, roots, replies, 0, 10).unwrap();
    assert_eq!(only.hits.len(), 1);
    assert_eq!(only.hits[0].thread.id, "c");
}

#[test]
fn a_reply_excerpt_is_one_line_around_the_match() {
    let long = format!("{}needle\n{}", "x".repeat(200), "y".repeat(300));
    let line = reply_excerpt(&long, "NEEDLE");
    assert!(line.contains("needle") && !line.contains('\n'));
    assert!(
        line.starts_with('\u{2026}') && line.ends_with('\u{2026}'),
        "{line}"
    );
    assert!(line.chars().count() < 200);
    assert_eq!(reply_excerpt("short needle", "needle"), "short needle");
}
