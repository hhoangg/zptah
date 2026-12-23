//! Saving a blob history costs the blocks it changes, not the whole history, and a
//! tool input never gets stored more than once, capped.
use super::*;
use blocks::{MAX_CAPTION, MAX_INPUT_STRING, MAX_OUTPUT};
use history::{BLOCKS_HASHED, FULL_BUILDS};
use std::path::Path;

fn blocks_hashed() -> usize {
    BLOCKS_HASHED.with(|count| count.get())
}
fn full_builds() -> usize {
    FULL_BUILDS.with(|count| count.get())
}

fn insert(store: &Store, blocks: &[Value]) -> (i64, String) {
    let original = "history-session-uuid";
    store
        .conn
        .execute(
            "INSERT INTO sessions(id,cwd,harness,model,model_settings,runtime_mode,title,blocks_json,created_at,updated_at,has_user_message)
             VALUES(?1,'/project','codex','codex:model-one','{}','auto-accept-edits','Title',?2,100,200,1)",
            params![original, json!(blocks).to_string()],
        )
        .unwrap();
    let id = store
        .sessions()
        .unwrap()
        .into_iter()
        .find(|s| store.persisted_session_id(s.id).unwrap() == original)
        .unwrap()
        .id;
    (id, original.into())
}

fn conversation(turns: usize) -> Vec<Value> {
    (0..turns)
        .flat_map(|turn| {
            [
                json!({"id":format!("u{turn}"),"role":"user","text":format!("Question {turn}"),"future":{"n":turn}}),
                json!({"id":format!("a{turn}"),"role":"assistant","text":format!("Answer {turn}")}),
            ]
        })
        .collect()
}

fn big_tool(index: usize, size: usize) -> Value {
    let big = "A".repeat(size);
    json!({
        "id": format!("tool-{index}"), "role": "tool", "text": big,
        "tool": {
            "callId": format!("call-{index}"), "kind": "execute", "title": big,
            "status": "completed", "nativeName": "Bash",
            "nativeInput": json!({"command": big}).to_string(),
            "preview": {"title": big},
        },
    })
}

fn stored_bytes(store: &Store, original: &str) -> i64 {
    store
        .conn
        .query_row(
            "SELECT octet_length(blocks_json) FROM sessions WHERE id=?1",
            [original],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn a_flush_of_a_large_history_reads_and_hashes_only_the_changed_tail() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let blocks = conversation(300);
    let (id, _) = insert(&store, &blocks);
    let mut transcript = store.load_for_open(id, false).transcript.unwrap();
    // Opening already read the whole history once, and handed it to the first save.
    let builds = full_builds();
    let from = transcript.begin("user");
    transcript.append("First follow-up");
    store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap();
    assert_eq!(
        store.shared.as_ref().unwrap().history.borrow().ids().len(),
        1
    );

    let hashed = blocks_hashed();
    for text in [" and more", " and still more"] {
        transcript.append(text);
        store
            .write_rows(id, from, &transcript.rows[from..])
            .unwrap();
    }
    assert_eq!(
        full_builds(),
        builds,
        "the history was read and parsed again"
    );
    // Each flush re-hashes the tail it replaced, never the 600 blocks before it.
    let per_flush = (blocks_hashed() - hashed) / 2;
    assert!(per_flush <= 3, "{per_flush} blocks were hashed per flush");

    let saved = store.shared_blocks(id).unwrap();
    assert_eq!(saved.len(), blocks.len() + 1);
    assert_eq!(&saved[..blocks.len()], &blocks);
    assert_eq!(
        saved.last().unwrap()["text"],
        "First follow-up and more and still more"
    );
    assert!(store.shared.as_ref().unwrap().snapshots.borrow()[&id].matches(&saved));
}

#[test]
fn an_incremental_flush_writes_the_same_history_a_full_rewrite_does() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let blocks = conversation(40);
    let (id, _) = insert(&store, &blocks);
    let mut transcript = store.load(id).unwrap();
    // Edit a row in the middle of the history, then append.
    let middle = transcript.rows.len() - 7;
    transcript.rows[middle].text = "Edited in place".into();
    let from = transcript.begin("user");
    transcript.append("Appended");
    store
        .write_rows(id, middle, &transcript.rows[middle..])
        .unwrap();
    let mut expected = blocks::merge(&blocks, middle, &transcript.rows[middle..from + 1]).unwrap();
    let mut saved = store.shared_blocks(id).unwrap();
    // A new block gets a fresh identity on each merge; everything else must be equal.
    for history in [&mut expected, &mut saved] {
        history
            .last_mut()
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("id");
    }
    assert_eq!(saved, expected);
    assert_eq!(store.load(id).unwrap().rows, transcript.rows);
}

#[test]
fn commits_of_other_windows_that_leave_the_history_alone_do_not_rebuild_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let mut store = Store::open_monocode(&path).unwrap();
    let (id, original) = insert(&store, &conversation(50));
    let mut transcript = store.load(id).unwrap();
    let from = transcript.begin("user");
    transcript.append("One");
    store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap();
    let builds = full_builds();
    // Another window saves something else of this session, then the history itself.
    Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE sessions SET updated_at=updated_at+1 WHERE id=?1",
            [&original],
        )
        .unwrap();
    transcript.append(" two");
    store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap();
    assert_eq!(
        full_builds(),
        builds,
        "an unrelated commit forced a rebuild"
    );

    Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE sessions SET blocks_json=json_set(blocks_json,'$[0].future','edited') WHERE id=?1",
            [&original],
        )
        .unwrap();
    transcript.append(" three");
    let error = store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap_err();
    assert!(error.contains("changed in another window"), "{error}");
}

#[test]
fn a_huge_tool_input_is_capped_and_kept_once() {
    let mut block = big_tool(0, 100_000);
    assert!(blocks::cap_block(&mut block));
    let tool = &block["tool"];
    assert!(block["text"].as_str().unwrap().len() <= MAX_CAPTION);
    assert!(tool["title"].as_str().unwrap().len() <= MAX_CAPTION);
    assert!(tool["preview"]["title"].as_str().unwrap().len() <= MAX_CAPTION);
    for caption in [&block["text"], &tool["title"], &tool["preview"]["title"]] {
        assert!(caption.as_str().unwrap().contains("[truncated "));
    }
    // The input stays valid JSON, with its one large string cut and marked.
    let input: Value = serde_json::from_str(tool["nativeInput"].as_str().unwrap()).unwrap();
    let command = input["command"].as_str().unwrap();
    assert!(command.len() <= MAX_INPUT_STRING && command.contains("[truncated "));
    assert!(block.to_string().len() < MAX_INPUT_STRING + 4 * MAX_CAPTION);
    // Capping is stable, and a block that fits is never touched.
    assert!(!blocks::cap_block(&mut block));
    let mut small = big_tool(1, 200);
    let before = small.clone();
    assert!(!blocks::cap_block(&mut small));
    assert_eq!(small, before);
    let mut multibyte = big_tool(2, 0);
    multibyte["text"] = json!("é".repeat(MAX_CAPTION));
    assert!(blocks::cap_block(&mut multibyte));
    assert!(multibyte["text"].as_str().unwrap().len() <= MAX_CAPTION);
}

#[test]
fn a_new_tool_call_is_saved_capped_not_four_times() {
    let call = crate::tool::ToolCall {
        name: "Bash".into(),
        input: json!({"command": "B".repeat(95_000)}).to_string(),
        ..crate::tool::ToolCall::new("call-1", "Bash")
    };
    let row = Row {
        role: "tool".into(),
        text: serde_json::to_string(&call).unwrap(),
        first: true,
        sent_at: Some(1),
    };
    let saved = blocks::merge(&[], 0, &[row]).unwrap();
    let size = saved[0].to_string().len();
    assert!(
        size < 2 * MAX_INPUT_STRING,
        "{size} bytes for one 95 KB input"
    );
}

#[test]
fn a_legacy_history_of_huge_inputs_loads_small_and_is_saved_small() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let mut blocks = conversation(2);
    blocks.extend((0..60).map(|i| big_tool(i, 95_000)));
    let (id, original) = insert(&store, &blocks);
    let legacy = stored_bytes(&store, &original);
    assert!(legacy > 60 * 4 * 95_000);

    let mut transcript = store.load_for_open(id, false).transcript.unwrap();
    // Opening wrote the capped history back, once: an open-only session does not pay the
    // parse of the full text again on its next open.
    assert!(stored_bytes(&store, &original) < legacy / 4);
    let builds = full_builds();
    for row in &transcript.rows {
        assert!(
            row.text.len() < 2 * MAX_INPUT_STRING,
            "{} bytes",
            row.text.len()
        );
    }
    let from = transcript.begin("user");
    transcript.append("Continue");
    store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap();
    assert_eq!(full_builds(), builds, "the first save re-read the history");
    let saved = stored_bytes(&store, &original);
    assert!(
        saved < legacy / 4,
        "{saved} bytes after the save, {legacy} before"
    );
    // A second save keeps it small and changes nothing but the tail.
    transcript.append(" it");
    store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap();
    assert!(stored_bytes(&store, &original) < legacy / 4);
    assert_eq!(store.load(id).unwrap().rows, transcript.rows);
}

#[test]
fn outputs_names_presentations_and_agent_steps_are_capped_but_agent_fields_survive() {
    let big = "Z".repeat(300_000);
    let mut block = json!({
        "id": "agent", "role": "tool", "text": "Agent",
        "tool": {
            "kind": "agent", "title": "Agent", "nativeName": big,
            "detail": big, "rawOutput": big,
            "nativePresentation": {"title": big, "preview": {"lines": [big]}},
            "nativeInput": json!({"type":"collabAgentToolCall","name":"Reviewer","model":"m",
                "subagent_type":"explore","description":"Review","prompt": big}).to_string(),
        },
        "agentRun": {"name": "Reviewer", "steps": [
            {"id": "s", "nativeInput": json!({"command": big}).to_string(), "input": {"command": big}}
        ]},
    });
    assert!(blocks::cap_block(&mut block));
    let tool = &block["tool"];
    assert!(tool["nativeName"].as_str().unwrap().len() <= MAX_CAPTION);
    assert!(tool["detail"].as_str().unwrap().len() <= MAX_OUTPUT);
    assert!(tool["rawOutput"].as_str().unwrap().len() <= MAX_OUTPUT);
    assert!(tool["nativePresentation"]["title"].as_str().unwrap().len() <= MAX_CAPTION);
    assert!(
        tool["nativePresentation"]["preview"]["lines"][0]
            .as_str()
            .unwrap()
            .len()
            <= MAX_INPUT_STRING
    );
    let step = &block["agentRun"]["steps"][0];
    let native: Value = serde_json::from_str(step["nativeInput"].as_str().unwrap()).unwrap();
    assert!(native["command"].as_str().unwrap().len() <= MAX_INPUT_STRING);
    assert!(step["input"]["command"].as_str().unwrap().len() <= MAX_INPUT_STRING);
    // What `tasks::from_desktop` reads from the native input stays whole.
    let input: Value = serde_json::from_str(tool["nativeInput"].as_str().unwrap()).unwrap();
    assert_eq!(
        (
            input["type"].as_str(),
            input["name"].as_str(),
            input["model"].as_str(),
            input["subagent_type"].as_str(),
            input["description"].as_str()
        ),
        (
            Some("collabAgentToolCall"),
            Some("Reviewer"),
            Some("m"),
            Some("explore"),
            Some("Review")
        )
    );
    assert!(matches!(
        crate::tool::tasks::from_desktop(&block),
        Some(crate::tool::tasks::Panel::Agent(_))
    ));
    // An ordinary edit input of 40 KB is kept whole.
    let mut edit = big_tool(9, 0);
    edit["tool"]["nativeInput"] =
        json!(json!({"file_path": "a.rs", "content": "x".repeat(40_000)}).to_string());
    assert!(!blocks::cap_block(&mut edit));
}

#[test]
fn a_same_size_edit_by_another_window_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let mut store = Store::open_monocode(&path).unwrap();
    let (id, original) = insert(&store, &conversation(20));
    let mut transcript = store.load(id).unwrap();
    let from = transcript.begin("user");
    transcript.append("One");
    store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap();
    // "Question 0" and "Question 1" have the same length: the size does not move.
    let before = stored_bytes(&store, &original);
    Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE sessions SET blocks_json=replace(blocks_json,'Question 0','Question 1') WHERE id=?1",
            [&original],
        )
        .unwrap();
    assert_eq!(stored_bytes(&store, &original), before);
    transcript.append(" two");
    let error = store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap_err();
    assert!(error.contains("changed in another window"), "{error}");
    assert!(store.shared_blocks(id).unwrap()[0]["text"] == "Question 1");
}

#[test]
fn a_save_planned_before_another_window_wrote_is_not_landed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let mut store = Store::open_monocode(&path).unwrap();
    let (id, original) = insert(&store, &conversation(10));
    let mut transcript = store.load(id).unwrap();
    let from = transcript.begin("user");
    transcript.append("Streaming");
    // Step 1 under the lock, step 2 with no store at all, then another window writes.
    let mut plan = store.plan_write(id, from, None).unwrap();
    plan.assemble(&transcript.rows[from..]).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE sessions SET blocks_json=replace(blocks_json,'Answer 3','Answer X') WHERE id=?1",
            [&original],
        )
        .unwrap();
    let error = store
        .commit_write(plan, id, from, &transcript.rows[from..], None)
        .unwrap_err();
    assert!(error.contains("changed in another window"), "{error}");
    assert!(!store
        .shared_blocks(id)
        .unwrap()
        .iter()
        .any(|b| b["text"] == "Streaming"));
}

#[test]
fn a_three_step_save_lands_like_a_locked_one_and_costs_the_tail() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _) = insert(&store, &conversation(200));
    let mut transcript = store.load_for_open(id, false).transcript.unwrap();
    let from = transcript.begin("user");
    transcript.append("Streaming");
    let (builds, hashed) = (full_builds(), blocks_hashed());
    let mut plan = store.plan_write(id, from, None).unwrap();
    plan.assemble(&transcript.rows[from..]).unwrap();
    store
        .commit_write(plan, id, from, &transcript.rows[from..], None)
        .unwrap();
    assert_eq!(full_builds(), builds);
    assert!(blocks_hashed() - hashed <= 3);
    assert_eq!(
        store.shared_blocks(id).unwrap().last().unwrap()["text"],
        "Streaming"
    );
}

#[test]
fn an_accepted_message_is_saved_incrementally_and_replaces_its_draft() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let mut blocks = conversation(100);
    // A queued draft sits before the newest turns.
    blocks.insert(
        150,
        json!({"id":"queued","role":"user","text":"Next","draft":true}),
    );
    let (id, _) = insert(&store, &blocks);
    let mut transcript = store.load_for_open(id, false).transcript.unwrap();
    let builds = full_builds();
    let from = transcript.begin("user");
    transcript.append("Next");
    store
        .write_rows_with_message(id, from, &transcript.rows[from..], Some("queued"))
        .unwrap();
    assert_eq!(
        full_builds(),
        builds,
        "an accepted send read the whole history"
    );
    let saved = store.shared_blocks(id).unwrap();
    assert!(!saved.iter().any(|b| b["id"] == "queued"));
    assert_eq!(saved.last().unwrap()["appRequestId"], "queued");
    assert_eq!(saved.len(), blocks.len());
    assert!(store.shared.as_ref().unwrap().snapshots.borrow()[&id].matches(&saved));
}

#[test]
fn the_history_cache_drops_the_least_recently_used_and_deleted_sessions() {
    let block = json!({"id":"a","role":"user","text":"x"});
    let make = || history::History::from_blocks_for_test(std::slice::from_ref(&block));
    let size = make().raw_len();
    let mut cache = history::HistoryCache::with_limit(size * 2 + 1);
    for id in 1..=3 {
        cache.put(id, make());
    }
    assert_eq!(cache.ids(), vec![2, 3], "the oldest entry went first");
    assert!(cache.bytes() <= size * 2 + 1);
    // Taking and putting back makes an entry the newest.
    let kept = cache.take(2).unwrap();
    cache.put(2, kept);
    cache.put(4, make());
    assert_eq!(cache.ids(), vec![2, 4], "2 was used more recently than 3");
    // A deleted session leaves the cache.
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _) = insert(&store, &conversation(3));
    let mut transcript = store.load(id).unwrap();
    let from = transcript.begin("user");
    transcript.append("Hi");
    store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap();
    assert_eq!(
        store.shared.as_ref().unwrap().history.borrow().ids(),
        vec![id]
    );
    store.delete(id).unwrap();
    assert!(store
        .shared
        .as_ref()
        .unwrap()
        .history
        .borrow()
        .ids()
        .is_empty());
}

#[test]
fn a_save_lands_when_another_connection_committed_an_unrelated_change_meanwhile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let mut store = Store::open_monocode(&path).unwrap();
    let (id, original) = insert(&store, &conversation(100));
    let mut transcript = store.load_for_open(id, false).transcript.unwrap();
    let from = transcript.begin("user");
    transcript.append("Streaming");
    let builds = full_builds();
    let mut plan = store.plan_write(id, from, None).unwrap();
    plan.assemble(&transcript.rows[from..]).unwrap();
    // Something else commits (the session's other columns here, another session in practice);
    // its blocks are untouched.
    Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE sessions SET updated_at=updated_at+1 WHERE id=?1",
            [&original],
        )
        .unwrap();
    store
        .commit_write(plan, id, from, &transcript.rows[from..], None)
        .unwrap();
    assert_eq!(
        full_builds(),
        builds,
        "the save fell back to a full rebuild"
    );
    assert_eq!(
        store.shared_blocks(id).unwrap().last().unwrap()["text"],
        "Streaming"
    );
    // And the next save still finds its history cached.
    transcript.append(" more");
    store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap();
    assert_eq!(full_builds(), builds);
}

#[test]
fn a_plain_read_does_not_reseed_the_cache_or_stale_a_planned_save() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _) = insert(&store, &conversation(50));
    let mut transcript = store.load_for_open(id, false).transcript.unwrap();
    let from = transcript.begin("user");
    transcript.append("Streaming");
    let mut plan = store.plan_write(id, from, None).unwrap();
    plan.assemble(&transcript.rows[from..]).unwrap();
    let generation = store.history_generation(id);
    // A mobile transcript read happens between the steps.
    store.load(id).unwrap();
    assert_eq!(store.history_generation(id), generation);
    let builds = full_builds();
    store
        .commit_write(plan, id, from, &transcript.rows[from..], None)
        .unwrap();
    assert_eq!(full_builds(), builds);
    // A history nobody opened is not cached.
    let other = store.create("codex", "/project").unwrap().id;
    store.load(other).unwrap();
    assert_eq!(
        store.shared.as_ref().unwrap().history.borrow().ids(),
        vec![id]
    );
}

#[test]
fn opening_keeps_the_stored_text_of_blocks_capping_did_not_change() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    // Two spaces after the first comma: a stored text this app would not write itself.
    let original = "spaced-session";
    let blocks = format!(
        "[{{\"id\":\"u0\",  \"role\":\"user\",\"text\":\"Hello\"}},{}]",
        json!({"id":"a0","role":"assistant","text":"Hi"})
    );
    store
        .conn
        .execute(
            "INSERT INTO sessions(id,cwd,harness,model,model_settings,runtime_mode,title,blocks_json,created_at,updated_at,has_user_message)
             VALUES(?1,'/project','codex','codex:model-one','{}','auto-accept-edits','Title',?2,100,200,1)",
            params![original, blocks],
        )
        .unwrap();
    let id = store
        .sessions()
        .unwrap()
        .into_iter()
        .find(|s| store.persisted_session_id(s.id).unwrap() == original)
        .unwrap()
        .id;
    let mut transcript = store.load_for_open(id, false).transcript.unwrap();
    let from = transcript.begin("user");
    transcript.append("More");
    store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap();
    assert!(stored_bytes(&store, original) > 0);
    let raw: String = store
        .conn
        .query_row(
            "SELECT blocks_json FROM sessions WHERE id=?1",
            [original],
            |row| row.get(0),
        )
        .unwrap();
    assert!(raw.contains("\"u0\",  \"role\""), "{raw}");
}
