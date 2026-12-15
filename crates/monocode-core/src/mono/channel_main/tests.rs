use super::*;
use crate::mono::threads::{
    self, ensure_main, ensure_schema, finish_chat, insert, main_of, resolve_target, sessions_of,
    start_chat, MonoThread, RootBody, RouteEvent, Target, ThreadSource, ThreadStatus,
    CHAT_REPLY_MAX_CHARS, MONO_THREADS_TABLE,
};
use crate::mono::{instructions, instructions_for_role, ChatType, Mono, SessionRole};
use rusqlite::Connection;
use std::path::Path;

fn conn() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    conn
}
fn threads_mono(id: &str) -> Mono {
    Mono {
        id: id.into(),
        chat_type: ChatType::Threads,
        ..Mono::default()
    }
}
fn row(mono: &str, id: &str, source: ThreadSource, text: &str, at: u64) -> MonoThread {
    let mut t = MonoThread::new(mono, source, "You", text, ThreadStatus::Done, at);
    t.id = id.into();
    t
}
fn app() -> &'static Path {
    Path::new("/bin/app")
}

#[test]
fn an_old_database_gains_the_main_index_and_keeps_its_rows() {
    let conn = Connection::open_in_memory().unwrap();
    let old: String = MONO_THREADS_TABLE
        .lines()
        .filter(|line| !line.contains("mono_threads_main"))
        .collect::<Vec<_>>()
        .join("\n");
    conn.execute_batch(&old).unwrap();
    let mut single = row("m", "s", ThreadSource::Single, "", 1);
    single.session_id = Some(7);
    insert(&conn, &single).unwrap();
    insert(&conn, &row("m", "a", ThreadSource::You, "topic a", 2)).unwrap();
    let index = |conn: &Connection| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name='mono_threads_main'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(index(&conn), 0);
    ensure_schema(&conn).unwrap();
    ensure_schema(&conn).unwrap();
    assert_eq!(index(&conn), 1);
    assert_eq!(
        threads::get(&conn, "a").unwrap().unwrap().root_excerpt,
        "topic a"
    );
    assert_eq!(threads::single_of(&conn, "m").unwrap().unwrap().id, "s");
    assert_eq!(sessions_of(&conn, "m").unwrap(), vec![7]);
}

#[test]
fn ensure_main_is_for_threads_monos_idempotent_and_unique() {
    let conn = conn();
    assert!(ensure_main(&conn, &Mono::default(), 1).unwrap().is_none());
    let mono = threads_mono("m");
    let (first, created) = ensure_main(&conn, &mono, 1).unwrap().unwrap();
    assert!(created);
    assert_eq!(first.source, ThreadSource::Main);
    assert_eq!(first.session_id, None);
    let (again, created) = ensure_main(&conn, &mono, 2).unwrap().unwrap();
    assert!(!created);
    assert_eq!(again.id, first.id);
    assert_eq!(main_of(&conn, "m").unwrap().unwrap().id, first.id);
    // The unique index refuses a second main row of one Mono, and allows one per Mono.
    assert!(insert(&conn, &row("m", "x", ThreadSource::Main, "", 3)).is_err());
    assert!(insert(&conn, &row("n", "y", ThreadSource::Main, "", 3)).is_ok());
}

#[test]
fn the_main_row_is_no_thread_but_keeps_its_session() {
    let conn = conn();
    let (main, _) = ensure_main(&conn, &threads_mono("m"), 100)
        .unwrap()
        .unwrap();
    threads::set_session(&conn, &main.id, Some(42)).unwrap();
    let mut running = row("m", "r", ThreadSource::You, "needle one", 5);
    running.status = ThreadStatus::Running;
    running.session_id = Some(43);
    insert(&conn, &running).unwrap();
    insert(&conn, &row("m", "c", ThreadSource::Chat, "needle two", 6)).unwrap();
    // Make the main row look busy and unread: it still must not count.
    conn.execute(
        "UPDATE mono_threads SET status='running', unread=1, root_excerpt='needle main' WHERE id=?1",
        [&main.id],
    )
    .unwrap();

    let page = threads::page(&conn, "m", &threads::ThreadFilter::default(), None).unwrap();
    let ids: Vec<_> = page.threads.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["c", "r"]);
    let counts = threads::counts(&conn, "m").unwrap();
    assert_eq!((counts.running, counts.unread), (1, 0));
    let found: Vec<_> = threads::search(&conn, "m", "needle", 10)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(found.len(), 2);
    assert!(!found.contains(&main.id));
    let short: Vec<_> = threads::search(&conn, "m", "ma", 10).unwrap();
    assert!(short.iter().all(|t| t.source != ThreadSource::Main));
    assert_eq!(threads::last_activity(&conn, "m").unwrap(), 6);
    assert_eq!(
        threads::thread_sessions(&conn, "m", 0, 10).unwrap().len(),
        1
    );
    // Ownership lookup and deletion still cover the main session.
    let mut all = sessions_of(&conn, "m").unwrap();
    all.sort();
    assert_eq!(all, vec![42, 43]);
    assert!(threads::session_index(&conn)
        .unwrap()
        .iter()
        .any(|(session, _, id)| *session == 42 && *id == main.id));
    let mut gone = threads::delete_mono_rows(&conn, "m").unwrap();
    gone.sort();
    assert_eq!(gone, vec![42, 43]);
    assert!(main_of(&conn, "m").unwrap().is_none());
}

#[test]
fn root_body_reads_old_json_and_stays_identical_without_the_new_fields() {
    let old = r#"{"text":"report","run":null,"cards":["c"]}"#;
    let body = RootBody::parse(old);
    assert_eq!(body.text, "report");
    assert_eq!(body.reply, None);
    assert!(!body.queued);
    assert_eq!(body.to_json(), old);
    assert_eq!(RootBody::parse("plain text").text, "plain text");
}

#[test]
fn a_chat_row_round_trips_from_queued_to_answered() {
    let conn = conn();
    let chat = MonoThread::new_chat("m", "hello there", true, 10);
    assert_eq!(chat.source, ThreadSource::Chat);
    assert_eq!(chat.status, ThreadStatus::Quiet);
    assert_eq!(chat.root_excerpt, "hello there");
    assert!(RootBody::parse(chat.root_body.as_deref().unwrap()).queued);
    assert_eq!(
        MonoThread::new_chat("m", "x", false, 10).status,
        ThreadStatus::Running
    );
    insert(&conn, &chat).unwrap();
    assert!(start_chat(&conn, &chat.id, 20).unwrap());
    let started = threads::get(&conn, &chat.id).unwrap().unwrap();
    assert_eq!(started.status, ThreadStatus::Running);
    assert!(!RootBody::parse(started.root_body.as_deref().unwrap()).queued);
    let long = "a".repeat(CHAT_REPLY_MAX_CHARS + 50);
    assert!(finish_chat(&conn, &chat.id, &long, ThreadStatus::Done, 30).unwrap());
    let done = threads::get(&conn, &chat.id).unwrap().unwrap();
    assert_eq!(
        (done.status, done.last_activity_at, done.reply_count),
        (ThreadStatus::Done, 30, 1)
    );
    let body = RootBody::parse(done.root_body.as_deref().unwrap());
    assert_eq!(body.text, "hello there");
    assert_eq!(body.reply.unwrap().chars().count(), CHAT_REPLY_MAX_CHARS);
    // Only a chat row can be finished this way.
    insert(&conn, &row("m", "t", ThreadSource::You, "t", 1)).unwrap();
    assert!(!finish_chat(&conn, "t", "no", ThreadStatus::Done, 2).unwrap());
    assert!(!finish_chat(&conn, "missing", "no", ThreadStatus::Done, 2).unwrap());
}

#[test]
fn the_source_names_round_trip_and_serialize_in_lowercase() {
    for (source, name) in [(ThreadSource::Main, "main"), (ThreadSource::Chat, "chat")] {
        assert_eq!(source.as_str(), name);
        assert_eq!(ThreadSource::parse(name), Some(source));
        assert_eq!(
            serde_json::to_string(&source).unwrap(),
            format!("\"{name}\"")
        );
    }
}

#[test]
fn only_a_threads_monos_main_message_goes_to_the_main_channel() {
    assert_eq!(
        resolve_target(ChatType::Threads, None, &RouteEvent::UserMain),
        Target::Main
    );
    assert_eq!(
        resolve_target(ChatType::Single, Some("perm"), &RouteEvent::UserMain),
        Target::Existing("perm".into())
    );
    assert_eq!(
        resolve_target(ChatType::Single, None, &RouteEvent::UserMain),
        Target::NeedsSingle
    );
}

#[test]
fn the_threads_actions_are_validated_strictly() {
    use crate::mono::api::validate;
    let ok = |action: &str, input: Value| validate(action, &input).unwrap();
    let bad = |action: &str, input: Value| validate(action, &input).unwrap_err();
    ok(
        "threads.open",
        json!({"title":"Fix CI","brief":"Look at the failing job"}),
    );
    ok(
        "threads.send",
        json!({"threadId":"t1","prompt":"also check lint"}),
    );
    ok("threads.list", json!({}));
    ok("threads.list", json!({"status":"needs_input","limit":30}));
    ok("threads.read", json!({"threadId":"t1"}));
    ok("threads.read", json!({"threadId":"t1","maxChars":6000}));

    bad("threads.open", json!({"title":"x"}));
    bad("threads.open", json!({"brief":"x"}));
    bad("threads.open", json!({"title":"  ","brief":"x"}));
    bad("threads.open", json!({"title":"x","brief":""}));
    bad("threads.open", json!({"title":"t".repeat(121),"brief":"x"}));
    ok("threads.open", json!({"title":"t".repeat(120),"brief":"x"}));
    bad("threads.open", json!({"title":"x","brief":"y","extra":1}));
    bad("threads.open", json!({"title":5,"brief":"y"}));
    bad("threads.send", json!({"threadId":"t1"}));
    bad("threads.send", json!({"threadId":"","prompt":"p"}));
    bad("threads.send", json!({"threadId":7,"prompt":"p"}));
    bad("threads.list", json!({"limit":0}));
    bad("threads.list", json!({"limit":31}));
    bad("threads.list", json!({"limit":"5"}));
    bad("threads.list", json!({"status":"paused"}));
    bad("threads.list", json!({"status":3}));
    bad("threads.read", json!({}));
    bad("threads.read", json!({"threadId":"t1","maxChars":0}));
    bad("threads.read", json!({"threadId":"t1","maxChars":6001}));
    bad("threads.read", json!({"threadId":"t1","maxChars":-1}));
    for status in ["running", "needs_input", "failed", "limit", "done", "quiet"] {
        ok("threads.list", json!({ "status": status }));
    }
    assert_eq!(
        list_request(&json!({})).unwrap(),
        ListRequest {
            status: None,
            limit: LIST_LIMIT
        }
    );
    assert_eq!(
        read_request(&json!({"threadId":" t1 "})).unwrap(),
        ReadRequest {
            thread_id: "t1".into(),
            max_chars: READ_DEFAULT_CHARS
        }
    );
}

#[test]
fn the_help_and_the_action_list_name_the_threads_actions() {
    for action in ACTIONS {
        assert!(
            crate::mono::bridge::HELP.contains(&format!("{action} {{")),
            "help lacks {action}"
        );
        assert!(fields(action).is_some());
    }
    assert!(crate::mono::bridge::tool_definitions()[0]["description"]
        .as_str()
        .unwrap()
        .contains("threads.open"));
}

#[test]
fn the_watch_nudges_once_at_either_threshold_and_never_after_a_thread_opened() {
    let mut calls = TurnWatch::new(1_000);
    for _ in 0..MAIN_NUDGE_TOOL_CALLS - 1 {
        assert_eq!(calls.record_call(1_000), None);
    }
    assert_eq!(calls.record_call(1_000), Some(NUDGE_TEXT));
    assert!(calls.nudged);
    assert_eq!(calls.record_call(1_000), None, "once per turn");

    let mut slow = TurnWatch::new(1_000);
    assert_eq!(slow.record_call(1_000 + MAIN_NUDGE_SECS * 1000 - 1), None);
    assert_eq!(
        slow.record_call(1_000 + MAIN_NUDGE_SECS * 1000),
        Some(NUDGE_TEXT)
    );

    let mut opened = TurnWatch::new(0);
    opened.mark_thread_opened();
    for _ in 0..20 {
        assert_eq!(opened.record_call(10_000_000), None);
    }
    assert_eq!(opened.tool_calls, 20);
    // A clock that went backwards never underflows.
    assert_eq!(TurnWatch::new(5_000).record_call(1_000), None);
    for text in ["threads.open", "one short line", "end your turn"] {
        assert!(NUDGE_TEXT.contains(text), "{text}");
    }
}

#[test]
fn tool_rows_of_any_kind_count_toward_the_nudge_without_double_counting_app_calls() {
    // A long Bash/Read chain seen in the transcript: the next app call carries the nudge.
    let mut chain = TurnWatch::new(1_000);
    chain.observe_tool_rows(MAIN_NUDGE_TOOL_CALLS - 1);
    assert_eq!(chain.total_calls(), MAIN_NUDGE_TOOL_CALLS - 1);
    assert_eq!(
        chain.record_call(1_000),
        None,
        "the call's own row is among the rows"
    );
    chain.observe_tool_rows(MAIN_NUDGE_TOOL_CALLS);
    assert_eq!(chain.record_call(1_000), Some(NUDGE_TEXT));

    // The app call is itself a tool row: seeing both is one call, not two.
    let mut both = TurnWatch::new(1_000);
    for _ in 0..MAIN_NUDGE_TOOL_CALLS - 2 {
        both.observe_tool_rows(both.tool_rows + 1);
        assert_eq!(both.record_call(1_000), None);
    }
    assert_eq!(both.total_calls(), MAIN_NUDGE_TOOL_CALLS - 2);

    // Observing never goes down and never nudges by itself.
    let mut watch = TurnWatch::new(1_000);
    watch.observe_tool_rows(50);
    watch.observe_tool_rows(3);
    assert_eq!(watch.tool_rows, 50);
    assert!(!watch.nudged);

    // A thread opened earlier keeps the nudge away.
    let mut opened = TurnWatch::new(1_000);
    opened.mark_thread_opened();
    opened.observe_tool_rows(50);
    assert_eq!(opened.record_call(1_000), None);
}

#[test]
fn summaries_skip_main_and_chat_rows_and_are_ordered_and_bounded() {
    let conn = conn();
    ensure_main(&conn, &threads_mono("m"), 999).unwrap();
    let mut a = row("m", "a", ThreadSource::You, &"long title ".repeat(40), 10);
    a.reply_count = 3;
    a.unread = true;
    a.status = ThreadStatus::NeedsInput;
    insert(&conn, &a).unwrap();
    insert(&conn, &row("m", "b", ThreadSource::Habit, "newer", 20)).unwrap();
    let chat = MonoThread::new_chat("m", "what time is it", false, 30);
    insert(&conn, &chat).unwrap();
    finish_chat(
        &conn,
        &chat.id,
        &"word ".repeat(200),
        ThreadStatus::Done,
        31,
    )
    .unwrap();
    insert(
        &conn,
        &row("other", "z", ThreadSource::You, "other mono", 40),
    )
    .unwrap();

    let all = thread_summaries(&conn, "m", None, 30).unwrap();
    let ids: Vec<_> = all.iter().map(|s| s.id.as_str()).collect();
    // The chat message is newer than both threads and is not listed.
    assert_eq!(ids, ["b", "a"]);
    assert!(all
        .iter()
        .all(|s| s.source != ThreadSource::Main && s.source != ThreadSource::Chat));
    assert_eq!(all[0].last_reply_excerpt, None);
    assert!(all[1].title.chars().count() <= TITLE_MAX_CHARS);
    assert!(all[1].unread && all[1].reply_count == 3);

    let waiting = thread_summaries(&conn, "m", Some(ThreadStatus::NeedsInput), 30).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(thread_summaries(&conn, "m", None, 1).unwrap().len(), 1);

    let json = to_json(&all);
    assert_eq!(json["count"], 2);
    assert_eq!(json["threads"][1]["replyCount"], 3);
    assert_eq!(json["threads"][1]["status"], "needs_input");
    assert!(json["threads"][0].get("lastReplyExcerpt").is_none());

    // The payload stays bounded however many threads there are.
    for i in 0..100u64 {
        let mut t = row(
            "big",
            &format!("t{i:03}"),
            ThreadSource::You,
            &"x".repeat(500),
            i,
        );
        t.status = ThreadStatus::Done;
        insert(&conn, &t).unwrap();
    }
    let big = thread_summaries(&conn, "big", None, 1000).unwrap();
    assert!(big.len() <= LIST_LIMIT);
    assert!(
        serde_json::to_string(&to_json(&big))
            .unwrap()
            .chars()
            .count()
            <= SUMMARIES_PAYLOAD_CHARS + 64
    );
}

#[test]
fn a_thread_is_addressable_only_by_the_mono_that_owns_it_and_never_the_main_row() {
    let conn = conn();
    let (main, _) = ensure_main(&conn, &threads_mono("m"), 1).unwrap().unwrap();
    insert(&conn, &row("m", "a", ThreadSource::You, "a", 2)).unwrap();
    assert_eq!(owned_thread(&conn, "m", "a").unwrap().id, "a");
    assert!(owned_thread(&conn, "n", "a").is_err());
    assert!(owned_thread(&conn, "m", &main.id).is_err());
    assert!(owned_thread(&conn, "m", "missing").is_err());
}

#[test]
fn the_main_role_gets_the_channel_rules_and_nothing_else_changes() {
    let single = Mono::default();
    for role in [SessionRole::Thread, SessionRole::Main] {
        assert_eq!(
            instructions_for_role(&single, app(), role),
            instructions(&single, app()),
            "a Single Mono's rules do not depend on the role"
        );
    }
    assert!(!instructions(&single, app()).contains("threads.open"));
    let mono = threads_mono("m");
    let thread = instructions(&mono, app());
    assert_eq!(
        instructions_for_role(&mono, app(), SessionRole::Thread),
        thread
    );
    assert!(!thread.contains("Channel and threads"));
    assert!(thread.contains(crate::mono::THREADS_RULE));
    assert!(thread.contains("goes to a background session"));
    let main = instructions_for_role(&mono, app(), SessionRole::Main);
    assert!(main.contains(crate::mono::THREADS_RULE));
    assert!(main.contains(CHANNEL_RULE));
    assert!(main.contains(MAIN_QUICK_RULES));
    assert!(!main.contains("goes to a background session"));
    assert_ne!(main, thread);
    for phrase in [
        "Reply directly in the channel",
        "greetings, thanks and small talk",
        "threads.list, threads.read",
        "threads.open {title,brief}",
        "delegated work (sessions.start)",
        "reports back later",
        "approval or input",
        "distinct topic",
        "one short line",
        "threads.send {threadId,prompt}",
        "not into a new thread",
        "how is everything going",
        "Do not post a choices card",
        "ask in plain text",
    ] {
        assert!(CHANNEL_RULE.contains(phrase), "rule lacks {phrase}");
    }
}

#[test]
fn the_single_rules_keep_their_quick_block_byte_for_byte() {
    let single = instructions(&Mono::default(), app());
    assert!(single.contains(
        "## Be quick\nThis is a live chat, so speed matters more than thoroughness. Think only as much as the message needs:\n- Greetings, thanks, small talk and simple questions: answer straight away in a sentence or two, with no deliberation and no tools.\n"
    ));
    assert!(single.contains(
        "- Keep replies short. Skip preamble, don't restate the question, and don't explain what you are going to do beyond that one opening line.\n\n## The app\n"
    ));
}

#[test]
fn the_context_carries_the_rules_of_its_role() {
    let mono = threads_mono("m");
    let files = crate::mono::files::AgentFiles {
        id: "m".into(),
        dir: String::new(),
        soul: Some("soul".into()),
        soul_hash: String::new(),
        memory: String::new(),
        memory_hash: String::new(),
        memory_path: String::new(),
        checkpoint: String::new(),
        board: String::new(),
        playbook: String::new(),
        playbook_hash: String::new(),
        topics: Vec::new(),
    };
    let main = crate::mono::context_for_role(&mono, &files, app(), false, None, SessionRole::Main);
    assert!(main.contains("## Channel and threads"));
    let thread = crate::mono::context(&mono, &files, app(), false, None);
    assert!(!thread.contains("## Channel and threads"));
    let in_system =
        crate::mono::context_for_role(&mono, &files, app(), true, None, SessionRole::Main);
    assert!(!in_system.contains("## Channel and threads"));
}

#[test]
fn many_newer_chat_rows_do_not_push_the_threads_out_of_the_list() {
    let conn = conn();
    insert(
        &conn,
        &row("m", "old-a", ThreadSource::You, "old thread", 1),
    )
    .unwrap();
    let mut failed = row("m", "old-b", ThreadSource::You, "failed thread", 2);
    failed.status = ThreadStatus::Failed;
    insert(&conn, &failed).unwrap();
    for i in 0..40u64 {
        let mut chat = MonoThread::new_chat("m", &format!("message {i}"), false, 100 + i);
        chat.id = format!("chat-{i:02}");
        chat.status = ThreadStatus::Failed;
        insert(&conn, &chat).unwrap();
    }
    let all = thread_summaries(&conn, "m", None, 30).unwrap();
    let ids: Vec<_> = all.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["old-b", "old-a"]);
    // The status filter leaves the failed chat rows out as well.
    let failed = thread_summaries(&conn, "m", Some(ThreadStatus::Failed), 30).unwrap();
    let ids: Vec<_> = failed.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["old-b"]);
}
