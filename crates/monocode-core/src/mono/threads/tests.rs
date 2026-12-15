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

/// What a build that does not know Threads leaves behind: the roster JSON without `chatType`
/// (and with a permanent chat session it made), next to the `mono_threads` rows of the Mono.
fn rewritten_by_an_older_build(store: &Store, id: &str, chat_type_json: &str, session: i64) {
    store
        .save_setting(
            "mono-roster",
            &format!(
                r#"{{"monos":[{{"id":"{id}","name":"Copy","sessionId":{session}{chat_type_json}}}]}}"#
            ),
        )
        .unwrap();
}
fn threads_store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("native.sqlite")).unwrap();
    (dir, store)
}
fn seed_threads_rows(store: &Store, mono: &str) {
    let conn = open(store).unwrap();
    ensure_schema(&conn).unwrap();
    let main = MonoThread::new(mono, ThreadSource::Main, "You", "", ThreadStatus::Done, 1);
    insert(&conn, &main).unwrap();
    let mut you = thread(mono, "t-you", 5);
    you.session_id = Some(501);
    insert(&conn, &you).unwrap();
}

#[test]
fn a_threads_mono_stays_threads_after_an_older_build_dropped_its_chat_type() {
    let (_dir, store) = threads_store();
    seed_threads_rows(&store, "m1");
    rewritten_by_an_older_build(&store, "m1", "", 900);
    let roster = crate::mono::Roster::load(&store).unwrap();
    let mono = roster.get("m1").unwrap();
    assert_eq!(mono.chat_type, ChatType::Threads);
    assert_eq!(mono.session_id, None);
    assert!(roster.hidden_sessions.contains(&900));
    let conn = open(&store).unwrap();
    assert!(single_of(&conn, "m1").unwrap().is_none());
    roster.save(&store).unwrap();
    let again = crate::mono::Roster::load(&store).unwrap();
    assert_eq!(again.get("m1").unwrap().chat_type, ChatType::Threads);
    assert_eq!(again.get("m1").unwrap().session_id, None);
}

#[test]
fn rows_of_a_threads_mono_beat_an_explicit_single_chat_type() {
    let (_dir, store) = threads_store();
    seed_threads_rows(&store, "m1");
    rewritten_by_an_older_build(&store, "m1", r#","chatType":"single""#, 900);
    let roster = crate::mono::Roster::load(&store).unwrap();
    assert_eq!(roster.get("m1").unwrap().chat_type, ChatType::Threads);
    assert!(roster.hidden_sessions.contains(&900));
    assert!(single_of(&open(&store).unwrap(), "m1").unwrap().is_none());
}

#[test]
fn an_id_in_the_threads_side_key_is_threads_even_without_rows() {
    let (_dir, store) = threads_store();
    store.save_setting("mono-threads-ids", r#"["m1"]"#).unwrap();
    rewritten_by_an_older_build(&store, "m1", "", 900);
    let roster = crate::mono::Roster::load(&store).unwrap();
    assert_eq!(roster.get("m1").unwrap().chat_type, ChatType::Threads);
    assert_eq!(roster.get("m1").unwrap().session_id, None);
    assert!(roster.hidden_sessions.contains(&900));
    assert!(single_of(&open(&store).unwrap(), "m1").unwrap().is_none());
}

#[test]
fn saving_a_roster_records_its_threads_monos_in_the_side_key() {
    let (_dir, store) = threads_store();
    let mut roster = crate::mono::Roster::default();
    let threads = roster.create_with(vec![], ChatType::Threads).id.clone();
    let single = roster.create(vec![]).id.clone();
    roster.save(&store).unwrap();
    let ids: Vec<String> =
        serde_json::from_str(&store.setting("mono-threads-ids").unwrap().unwrap()).unwrap();
    assert_eq!(ids, vec![threads]);
    assert!(!ids.contains(&single));
}

#[test]
fn a_real_single_mono_with_only_its_single_row_stays_single() {
    let (_dir, store) = threads_store();
    let mut roster = crate::mono::Roster::default();
    let id = roster.create(vec![]).id.clone();
    roster.get_mut(&id).unwrap().session_id = Some(11);
    roster.save(&store).unwrap();
    crate::mono::Roster::load(&store).unwrap();
    let again = crate::mono::Roster::load(&store).unwrap();
    let mono = again.get(&id).unwrap();
    assert_eq!(mono.chat_type, ChatType::Single);
    assert_eq!(mono.session_id, Some(11));
    assert!(again.hidden_sessions.is_empty());
}

#[test]
fn the_stray_single_row_of_a_threads_mono_is_not_listed_as_a_thread() {
    let conn = conn();
    insert(
        &conn,
        &MonoThread::new("m1", ThreadSource::Main, "You", "", ThreadStatus::Done, 1),
    )
    .unwrap();
    insert(&conn, &thread("m1", "t1", 5)).unwrap();
    insert(
        &conn,
        &MonoThread::new("m1", ThreadSource::Single, "You", "", ThreadStatus::Done, 9),
    )
    .unwrap();
    let rows = rows_of(&conn, "m1");
    assert_eq!(
        rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["t1"]
    );
}

#[test]
fn the_stray_single_row_of_a_threads_mono_is_not_counted() {
    let conn = conn();
    insert(
        &conn,
        &MonoThread::new("m1", ThreadSource::Main, "You", "", ThreadStatus::Done, 1),
    )
    .unwrap();
    insert(&conn, &thread("m1", "t1", 5)).unwrap();
    let mut stray = MonoThread::new(
        "m1",
        ThreadSource::Single,
        "You",
        "",
        ThreadStatus::Failed,
        99,
    );
    stray.unread = true;
    insert(&conn, &stray).unwrap();
    let counts = counts(&conn, "m1").unwrap();
    assert_eq!((counts.failed, counts.unread), (0, 0));
    assert_eq!(last_activity(&conn, "m1").unwrap(), 5);
}

#[test]
fn a_single_monos_own_row_is_still_counted() {
    let conn = conn();
    let mut row = MonoThread::new(
        "m1",
        ThreadSource::Single,
        "You",
        "",
        ThreadStatus::Failed,
        7,
    );
    row.unread = true;
    insert(&conn, &row).unwrap();
    let counts = counts(&conn, "m1").unwrap();
    assert_eq!((counts.failed, counts.unread), (1, 1));
    assert_eq!(last_activity(&conn, "m1").unwrap(), 7);
}

#[test]
fn a_threads_mono_stays_threads_in_the_shared_schema_too() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_monocode(&dir.path().join("monocode.db")).unwrap();
    seed_threads_rows(&store, "m1");
    rewritten_by_an_older_build(&store, "m1", "", 900);
    let roster = crate::mono::Roster::load(&store).unwrap();
    let mono = roster.get("m1").unwrap();
    assert_eq!(mono.chat_type, ChatType::Threads);
    assert_eq!(mono.session_id, None);
    assert!(roster.hidden_sessions.contains(&900));
    assert!(single_of(&open(&store).unwrap(), "m1").unwrap().is_none());
    roster.save(&store).unwrap();
    let again = crate::mono::Roster::load(&store).unwrap();
    assert_eq!(again.get("m1").unwrap().chat_type, ChatType::Threads);
}

#[test]
fn load_hides_heartbeat_run_sessions_the_roster_never_recorded() {
    let (_dir, store) = threads_store();
    let run = store.create("codex", "/home").unwrap();
    store
        .title(
            run.id,
            &format!("Cat \u{b7} {}", crate::mono::heartbeat::RUN_NAME),
        )
        .unwrap();
    let chat = store.create("codex", "/home").unwrap();
    store.title(chat.id, "Cat chat").unwrap();
    let prompt = crate::mono::heartbeat::message(None, &Default::default(), &[], "", 0, 1);
    let conn = Connection::open(store.database_path()).unwrap();
    for id in [run.id, chat.id] {
        conn.execute(
            "INSERT INTO native_rows(session_id,row_ix,role,body,first) VALUES(?1,0,'user',?2,1)",
            params![id, prompt],
        )
        .unwrap();
    }
    let roster = crate::mono::Roster::load(&store).unwrap();
    assert_eq!(roster.hidden_sessions, vec![run.id]);
    crate::mono::Roster::load(&store).unwrap();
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
            ..RootBody::default()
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
        ..RootBody::default()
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
        run: None,
    });
    let back: crate::mono::Mono =
        serde_json::from_str(&serde_json::to_string(&mono).unwrap()).unwrap();
    assert_eq!(back.held_posts, mono.held_posts);
    let none = serde_json::to_string(&crate::mono::Mono::default()).unwrap();
    assert!(!none.contains("heldPosts"), "an empty list is not written");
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

fn chat_row(id: &str, message: &str, status: ThreadStatus, queued: bool) -> MonoThread {
    let mut row = MonoThread::new_chat("m", "hello", queued, 5);
    row.id = id.to_owned();
    row.source_ref = Some(message.to_owned());
    row.status = status;
    row
}

#[test]
fn startup_fails_the_chat_rows_a_restart_left_unanswered_and_keeps_the_waiting_ones() {
    let conn = conn();
    for (id, message, status, queued) in [
        ("run", "m1", ThreadStatus::Running, false),
        ("ask", "m2", ThreadStatus::NeedsInput, false),
        ("lim", "m3", ThreadStatus::Limit, false),
        ("que", "m4", ThreadStatus::Quiet, true),
        ("wait", "m5", ThreadStatus::Quiet, true),
        ("done", "m6", ThreadStatus::Done, false),
        ("bad", "m7", ThreadStatus::Failed, false),
    ] {
        insert(&conn, &chat_row(id, message, status, queued)).unwrap();
    }
    // An old-style row with no message reference is settled too.
    let mut old = chat_row("old", "x", ThreadStatus::Running, false);
    old.source_ref = None;
    insert(&conn, &old).unwrap();
    // A plain running thread still becomes done.
    let mut work = thread("m", "work", 5);
    work.status = ThreadStatus::Running;
    insert(&conn, &work).unwrap();

    assert_eq!(reset_running(&conn).unwrap(), 1);
    let waiting = std::collections::HashSet::from(["m5".to_owned()]);
    assert_eq!(settle_chat_rows(&conn, &waiting, 99).unwrap(), 5);
    let row = |id: &str| get(&conn, id).unwrap().unwrap();
    for id in ["run", "ask", "lim", "que", "old"] {
        let settled = row(id);
        assert_eq!(settled.status, ThreadStatus::Failed, "{id}");
        let body = RootBody::parse(settled.root_body.as_deref().unwrap());
        assert_eq!(body.reply.as_deref(), Some(CHAT_INTERRUPTED), "{id}");
        assert!(!body.queued, "{id}");
    }
    let kept = row("wait");
    assert_eq!(kept.status, ThreadStatus::Quiet);
    assert!(RootBody::parse(kept.root_body.as_deref().unwrap()).queued);
    assert_eq!(row("done").status, ThreadStatus::Done);
    assert_eq!(row("bad").status, ThreadStatus::Failed);
    assert_eq!(row("work").status, ThreadStatus::Done);
    // Settled once: a second start changes nothing, and the failed count shows them.
    assert_eq!(settle_chat_rows(&conn, &waiting, 100).unwrap(), 0);
    assert_eq!(counts(&conn, "m").unwrap().failed, 6);
}

#[test]
fn a_chat_row_is_requeued_pointed_at_a_new_message_and_found_as_an_alias() {
    let conn = conn();
    insert(&conn, &chat_row("chat-a", "a", ThreadStatus::Failed, false)).unwrap();
    insert(&conn, &chat_row("chat-b", "b", ThreadStatus::Done, false)).unwrap();
    assert!(chat_aliases(&conn, "m").unwrap().is_empty());
    assert!(finish_chat(&conn, "chat-a", "oops", ThreadStatus::Failed, 6).unwrap());
    assert!(requeue_chat(&conn, "chat-a", "a2", 7).unwrap());
    let row = get(&conn, "chat-a").unwrap().unwrap();
    assert_eq!(row.status, ThreadStatus::Quiet);
    assert_eq!(row.source_ref.as_deref(), Some("a2"));
    let body = RootBody::parse(row.root_body.as_deref().unwrap());
    assert!(body.queued && body.reply.is_none());
    assert_eq!(row.reply_count, 0);
    assert_eq!(
        chat_aliases(&conn, "m").unwrap(),
        vec![("a2".to_owned(), "chat-a".to_owned())]
    );
    assert!(set_chat_message(&conn, "chat-a", "a3").unwrap());
    assert_eq!(
        get(&conn, "chat-a").unwrap().unwrap().source_ref.as_deref(),
        Some("a3")
    );
    // Only chat rows are requeued.
    insert(&conn, &thread("m", "plain", 5)).unwrap();
    assert!(!requeue_chat(&conn, "plain", "x", 8).unwrap());
    assert!(!set_chat_message(&conn, "plain", "x").unwrap());
}

#[test]
fn startup_fails_a_chat_row_whose_message_the_provider_took_but_the_outbox_still_holds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.sqlite");
    let mut store = Store::open(&path).unwrap();
    let session = store.create("codex", "/project").unwrap();
    let mut roster = crate::mono::Roster::default();
    let mono = roster.create(vec![]).id.clone();
    roster.get_mut(&mono).unwrap().chat_type = ChatType::Threads;
    let conn = open(&store).unwrap();
    let mut main = MonoThread::new(&mono, ThreadSource::Main, "You", "", ThreadStatus::Done, 1);
    main.session_id = Some(session.id);
    insert(&conn, &main).unwrap();
    for (id, message) in [("chat-sent", "sent"), ("chat-unsent", "unsent")] {
        let mut row = chat_row(id, message, ThreadStatus::Running, false);
        row.mono_id = mono.clone();
        insert(&conn, &row).unwrap();
        roster.get_mut(&mono).unwrap().outbox.push(Message {
            id: message.to_owned(),
            text: "hello".into(),
            sent_at: None,
            internal: false,
            error: None,
            attachments: Vec::new(),
            thread: Some(main.id.clone()),
        });
    }
    // The provider took "sent" (its receipt is saved) but the outbox was not pruned before the
    // app closed; "unsent" never left the outbox and is sent again.
    store
        .write_rows_with_message(session.id, 0, &[], Some("sent"))
        .unwrap();
    assert!(store
        .setting(&format!("mono-delivered:{}:sent", session.id))
        .unwrap()
        .is_some());
    startup(&store, &roster.monos, 50);
    let sent = get(&conn, "chat-sent").unwrap().unwrap();
    assert_eq!(sent.status, ThreadStatus::Failed);
    assert_eq!(
        RootBody::parse(sent.root_body.as_deref().unwrap())
            .reply
            .as_deref(),
        Some(CHAT_INTERRUPTED)
    );
    assert_eq!(
        get(&conn, "chat-unsent").unwrap().unwrap().status,
        ThreadStatus::Running
    );
}
