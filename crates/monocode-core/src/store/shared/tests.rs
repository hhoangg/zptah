use super::*;

/// The `mono_transcripts` table of the original desktop app (everything after `CREATE TABLE IF
/// NOT EXISTS mono_transcripts (`), kept as it was written so these tests can prove the shared
/// store reads and writes that layout unchanged.
const LEGACY_MONO_TRANSCRIPTS_SCHEMA: &str =
    include_str!("../../../tests/fixtures/legacy-desktop/mono_transcripts_schema.sql");
/// The first schema migration of the original desktop app's session store.
const LEGACY_SESSION_STORE_MIGRATION_V1: &str =
    include_str!("../../../tests/fixtures/legacy-desktop/session_store_migration_v1.sql");

#[test]
fn desktop_operator_access_restores_only_from_submitted_user_messages() {
    for (block, enabled) in [
        (
            json!({"role":"user", "text":"Start a session", "monocode":true}),
            true,
        ),
        (json!({"role":"user", "text":"/mono Start a session"}), true),
        (
            json!({"role":"user", "text":"/monocode Start a session"}),
            true,
        ),
        (
            json!({"role":"user", "text":"Start a session", "monocode":true, "draft":true}),
            false,
        ),
        (
            json!({"role":"user", "text":"Start a session", "monocode":true, "internal":true}),
            false,
        ),
        (
            json!({"role":"assistant", "text":"/mono Start a session", "monocode":true}),
            false,
        ),
        (json!({"role":"user", "text":"Start a session"}), false),
    ] {
        let store = Store::open_monocode(Path::new(":memory:")).unwrap();
        let (id, _) = saved(&store, json!([block]));
        assert_eq!(
            store.agent_settings(id).unwrap().unwrap().operator_enabled,
            enabled
        );
    }
}

#[test]
fn saved_turn_metrics_reload_with_the_same_revision() {
    // Without exact float parsing these reload one ULP away, and the next
    // save reports the conversation as changed in another window.
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let id = store.create("codex", "/project").unwrap().id;
    let blocks = [95.12525746447635, 99.55200675204587, 98.15813953488373]
        .map(|percent| {
            json!({"id":percent.to_string(),"role":"assistant","text":"Done",
            "turnMetrics":{"cacheHitPercent":percent}})
        })
        .to_vec();
    store.shared_store_blocks(id, &blocks).unwrap();
    assert!(HistoryRevision::of(&blocks).matches(&store.shared_blocks(id).unwrap()));
}

#[test]
fn streamed_indexed_mono_load_preserves_projection_and_revision_guards() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let schema = LEGACY_MONO_TRANSCRIPTS_SCHEMA;
    store
        .conn
        .execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS mono_transcripts ({schema}"
        ))
        .unwrap();
    let blocks = (0..1_000)
        .map(|i| {
            json!({
                "id":format!("block-{i}"), "role":if i % 2 == 0 { "user" } else { "assistant" },
                "text":format!("Saved message {i}: 🙂 café 漢字"),
                "future":{"preserved":true,"ordinal":i},
            })
        })
        .collect::<Vec<_>>();
    for blocks in [Vec::new(), blocks] {
        let id = store.create("codex", "/project").unwrap().id;
        let original = store.persisted_session_id(id).unwrap();
        store
            .conn
            .execute("INSERT INTO mono_transcripts VALUES(?1)", [&original])
            .unwrap();
        store.shared_store_blocks(id, &blocks).unwrap();
        let mut loaded = store.load(id).unwrap();
        assert_eq!(loaded.rows, blocks::project(&blocks).unwrap());
        assert_eq!(
            store.shared.as_ref().unwrap().snapshots.borrow()[&id],
            HistoryRevision::of(&blocks)
        );
        let from = loaded.begin("user");
        loaded.append("Continue the same conversation");
        store.write_rows(id, from, &loaded.rows[from..]).unwrap();
        assert_eq!(&store.shared_blocks(id).unwrap()[..blocks.len()], &blocks);
        store.conn.execute("UPDATE mono_blocks SET block_json=json_set(block_json,'$.future.external',true) WHERE session_id=?1 AND seq=1", [&original]).unwrap();
        let error = store
            .write_rows(id, from, &loaded.rows[from..])
            .unwrap_err();
        assert!(error.contains("changed in another window"), "{error}");
    }
}

fn indexed_mono(store: &mut Store, turns: usize) -> (i64, String, Vec<Value>) {
    let blocks = (0..turns)
        .flat_map(|turn| {
            [
                json!({"id":format!("prompt-{turn}"),"role":"user","text":format!("Question {turn}"),
                       "sentAt":turn,"startedAt":turn,"durationMs":5,
                       "turnModel":{"harness":"codex","id":"codex:model","name":"Model"}}),
                json!({"id":format!("answer-{turn}"),"role":"assistant","text":format!("Answer {turn}")}),
            ]
        })
        .collect::<Vec<_>>();
    let (id, original) = indexed_blocks(store, &blocks);
    (id, original, blocks)
}

/// A long indexed Mono holding `blocks`, as a newly opened store sees it.
fn indexed_blocks(store: &mut Store, blocks: &[Value]) -> (i64, String) {
    let schema = LEGACY_MONO_TRANSCRIPTS_SCHEMA;
    store
        .conn
        .execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS mono_transcripts ({schema}"
        ))
        .unwrap();
    let id = store.create("codex", "/project").unwrap().id;
    let original = store.persisted_session_id(id).unwrap();
    store
        .conn
        .execute("INSERT INTO mono_transcripts VALUES(?1)", [&original])
        .unwrap();
    store.shared_store_blocks(id, blocks).unwrap();
    // As a newly opened store would: no window or revision chosen yet.
    store.shared.as_ref().unwrap().windows.borrow_mut().clear();
    store
        .shared
        .as_ref()
        .unwrap()
        .snapshots
        .borrow_mut()
        .clear();
    (id, original)
}

#[test]
fn desktop_habit_reports_are_dated_by_their_run() {
    let rows = blocks::project(&[
        json!({"id":"habit","role":"assistant","text":"Report","monoHabit":{"at":1792224228054u64,"id":"h"}}),
        json!({"id":"sent","role":"assistant","text":"Reply","sentAt":5,"monoHabit":{"at":9}}),
    ])
    .unwrap();
    assert_eq!(rows[0].sent_at, Some(1792224228054));
    assert_eq!(rows[1].sent_at, Some(5), "an explicit send time wins");
}

#[test]
fn a_long_indexed_mono_opens_on_its_newest_turns_and_pages_older_ones() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _, blocks) = indexed_mono(&mut store, 25);

    let window = store.load(id).unwrap();
    assert_eq!(window.rows, blocks::project(&blocks[30..]).unwrap());
    assert_eq!(window.rows[0].text, "Question 15");
    let turns = store.agent_settings(id).unwrap().unwrap().turns;
    assert!(turns.contains_key(&1), "receipts count from the window");
    assert_eq!(turns[&1].started_at, Some(15));

    let before = store.history_before(id).unwrap().unwrap();
    let page = store.load_before(id, before, false).unwrap();
    assert_eq!(page.rows, blocks::project(&blocks[10..30]).unwrap());
    assert_eq!(page.turns[&1].started_at, Some(5));
    let last = store.load_before(id, page.before.unwrap(), false).unwrap();
    assert_eq!(last.rows, blocks::project(&blocks[..10]).unwrap());
    assert_eq!(last.before, None);
    let all = store.load_before(id, before, true).unwrap();
    assert_eq!(all.rows, blocks::project(&blocks[..30]).unwrap());
    assert_eq!(all.before, None);

    // The window stays put once rows are numbered from it.
    let mut grown = Transcript {
        rows: window.rows.clone(),
    };
    let from = grown.begin("user");
    grown.append("Continue");
    store.write_rows(id, from, &grown.rows[from..]).unwrap();
    assert_eq!(store.load(id).unwrap().rows, grown.rows);
    assert_eq!(store.history_before(id).unwrap(), Some(before));
}

#[test]
fn window_saves_never_rewrite_or_drop_turns_before_it() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, original, blocks) = indexed_mono(&mut store, 25);
    let older = |store: &Store| {
        let mut query = store
            .conn
            .prepare("SELECT seq,block_json FROM mono_blocks WHERE session_id=?1 AND block_id GLOB '*-[0-9]' ORDER BY seq")
            .unwrap();
        query
            .query_map([&original], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let before = older(&store);
    assert_eq!(before.len(), 20, "turns 0-9 sit before the window");

    // Rewriting the window's first message re-sequences the window only.
    let mut window = store.load(id).unwrap();
    window.rows[0].text = "Edited question".into();
    store.write_rows(id, 0, &window.rows[..1]).unwrap();
    let mut inserted = store.shared_blocks(id).unwrap();
    inserted.insert(
        1,
        json!({"id":"inserted","role":"assistant","text":"Inserted"}),
    );
    store.shared_store_blocks(id, &inserted).unwrap();

    assert_eq!(older(&store), before);
    assert_eq!(store.shared_all_blocks(id).unwrap()[..30], blocks[..30]);
    assert_eq!(store.shared_blocks(id).unwrap(), inserted);
    assert_eq!(
        store.shared_blocks(id).unwrap()[0]["text"],
        "Edited question"
    );
    let turns: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM mono_turns WHERE session_id=?1",
            [&original],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(turns, 25);
    // A store opened after the insertion still sees all 25 turns in order.
    store.shared.as_ref().unwrap().windows.borrow_mut().clear();
    let page = store
        .load_before(id, store.history_before(id).unwrap().unwrap(), true)
        .unwrap();
    assert_eq!(page.rows, blocks::project(&blocks[..30]).unwrap());
}

#[test]
fn desktop_sidebar_recovers_only_hidden_launches_of_listed_callers_without_history_reads() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("monocode.db");
    let store = Store::open_monocode(&path).unwrap();
    store.conn.execute_batch("CREATE TABLE orchestration_workers(session_id TEXT PRIMARY KEY, lead_id TEXT NOT NULL)").unwrap();
    for (id, cwd, hidden, user) in [
        ("listed-caller", "/project", false, true),
        ("app-listed-caller-review-task", "/project", true, true),
        ("app-listed-caller-other-project", "/other", true, true),
        ("mono-conversation", "/project", true, true),
        ("app-mono-conversation-task", "/project", true, true),
        ("blank-caller", "/project", false, false),
        ("app-blank-caller-task", "/project", true, true),
        ("worker", "/project", false, true),
        ("app-worker-task", "/project", true, true),
        ("inbox", "/project", false, true),
    ] {
        store.conn.execute("INSERT INTO sessions(id,cwd,harness,model,runtime_mode,title,blocks_json,created_at,updated_at,has_user_message,sidebar_hidden) VALUES(?1,?2,'codex','codex:model','supervised',?1,'not JSON',1,2,?3,?4)", params![id,cwd,user,hidden]).unwrap();
    }
    store
        .conn
        .execute(
            "INSERT INTO orchestration_workers VALUES('worker','listed-caller')",
            [],
        )
        .unwrap();
    store
        .conn
        .execute("UPDATE sessions SET inbox_ask='ask' WHERE id='inbox'", [])
        .unwrap();
    let schema_version: i64 = store
        .conn
        .query_row("PRAGMA schema_version", [], |r| r.get(0))
        .unwrap();
    drop(store);
    let original = std::fs::read(&path).unwrap();
    let store = Store::read_monocode(&path).unwrap();
    let sessions = store.sessions().unwrap();
    let ids: HashSet<_> = sessions
        .iter()
        .map(|s| store.persisted_session_id(s.id).unwrap())
        .collect();
    assert_eq!(
        ids,
        HashSet::from([
            "listed-caller".into(),
            "app-listed-caller-review-task".into(),
            "blank-caller".into()
        ])
    );
    let metadata = store.session_sidebar_metadata(&["/project".into()]);
    let child = store
        .resolve_existing_session_id("app-listed-caller-review-task")
        .unwrap();
    let parent = store.resolve_existing_session_id("listed-caller").unwrap();
    assert!(metadata.sidebar_hidden.contains(&child));
    assert_eq!(metadata.started_by[&child], parent);
    assert_eq!(
        store
            .conn
            .query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        schema_version
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(!path.with_file_name("monocode.db.gpui.json").exists());
}

#[test]
fn desktop_workspace_snapshot_restores_existing_ids_and_keeps_native_override() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let session = store.create("codex", "/project").unwrap();
    let original = store.persisted_session_id(session.id).unwrap();
    let source = json!({"projectCwd":"/project","activeTabId":"saved-tab","tabs":[
        {"id":"saved-tab","focusedId":original,"layout":{"type":"leaf","id":original}},
        {"id":"stale-tab","layout":{"type":"leaf","id":"999999"}}
    ]});
    store
        .conn
        .execute(
            "INSERT INTO workspace_snapshot VALUES(1,?1,1)",
            [source.to_string()],
        )
        .unwrap();
    assert_eq!(
        store.resolve_existing_session_id(&original),
        Some(session.id)
    );
    assert_eq!(store.resolve_existing_session_id("999999"), None);
    let workspace: Value = parse(&store.ui_state().unwrap().unwrap()).unwrap();
    assert_eq!(workspace["tabs"], json!([session.id]));
    assert_eq!(workspace["active"], session.id);
    assert_eq!(workspace["desktop_workspace_snapshot"], source);
    store
        .save_ui_state(r#"{"project":"/native","tabs":[]}"#)
        .unwrap();
    let workspace: Value = parse(&store.ui_state().unwrap().unwrap()).unwrap();
    assert_eq!(workspace["project"], "/native");
    assert_eq!(workspace["tabs"], json!([]));
    assert_eq!(workspace["desktop_workspace_snapshot"], source);
}

#[test]
fn search_connections_share_the_same_read_only_preference_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open_monocode(&directory.path().join("monocode.db")).unwrap();
    let reader = store.search_reader().unwrap().unwrap();
    assert!(std::ptr::eq(
        store.desktop_preferences().unwrap(),
        reader.desktop_preferences().unwrap()
    ));
    assert!(reader.create("codex", "/project").is_err());
}

#[test]
fn original_desktop_schema_opens_without_schema_or_history_migration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let schema = LEGACY_SESSION_STORE_MIGRATION_V1;
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(schema).unwrap();
    conn.execute("INSERT INTO sessions VALUES('old-string-id','/project','codex','codex:old','{}','supervised','Old title','thread','[{\"id\":\"u\",\"role\":\"user\",\"text\":\"Old history\"}]',1,2)",[]).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA schema_version", [], |r| r.get(0))
        .unwrap();
    let original = std::fs::read(&path).unwrap();
    let store = Store::open_monocode(&path).unwrap();
    let session = store.sessions().unwrap().pop().unwrap();
    assert_eq!(
        store.persisted_session_id(session.id).unwrap(),
        "old-string-id"
    );
    assert_eq!(store.load(session.id).unwrap().rows[0].text, "Old history");
    assert_eq!(
        conn.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        version
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(!path.with_file_name("monocode.db.gpui.json").exists());
}

#[test]
fn indexed_mono_history_stays_in_its_desktop_tables_with_block_ids_intact() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, source) = saved(&store, json!([]));
    let schema = LEGACY_MONO_TRANSCRIPTS_SCHEMA;
    store
        .conn
        .execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS mono_transcripts ({schema}"
        ))
        .unwrap();
    store
        .conn
        .execute("INSERT INTO mono_transcripts VALUES(?1)", [&source])
        .unwrap();
    let blocks = vec![
        json!({"id":"mono-prompt","role":"user","text":"Mono history","future":"keep"}),
        json!({"id":"mono-answer","role":"assistant","text":"Original answer"}),
        json!({"id":"mono-draft","role":"user","text":"Draft","draft":true}),
    ];
    let tx = store.conn.unchecked_transaction().unwrap();
    store.shared_store_blocks(id, &blocks).unwrap();
    tx.commit().unwrap();
    let first_raw: String = store
        .conn
        .query_row(
            "SELECT block_json FROM mono_blocks WHERE block_id='mono-prompt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let t = store.load(id).unwrap();
    assert_eq!(t.rows[0].text, "Mono history");
    let mut state = store.follow_ups(id).unwrap();
    state.draft = None;
    state.revision += 1;
    store.save_follow_ups(id, &state).unwrap();
    let mut t = store.load(id).unwrap();
    let from = t.begin("user");
    t.append("Continue");
    let mut store = store;
    store.write_rows(id, from, &t.rows[from..]).unwrap();
    assert_eq!(
        store
            .conn
            .query_row(
                "SELECT blocks_json FROM sessions WHERE id=?1",
                [&source],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "[]"
    );
    assert_eq!(
        store
            .conn
            .query_row(
                "SELECT block_json FROM mono_blocks WHERE block_id='mono-prompt'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        first_raw
    );
    assert_eq!(store.shared_blocks(id).unwrap()[0], blocks[0]);
    assert_eq!(
        store.shared_blocks(id).unwrap().last().unwrap()["text"],
        "Continue"
    );
}

#[test]
fn desktop_open_uses_existing_records_and_does_not_rewrite_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let store = Store::open_monocode(&path).unwrap();
    let row = store.create("codex", "/project").unwrap();
    let id = store.persisted_session_id(row.id).unwrap();
    assert!(id.parse::<i64>().is_err());
    assert_eq!(store.sessions().unwrap().len(), 1);
    drop(store);
    let original = std::fs::read(&path).unwrap();
    let store = Store::open_monocode(&path).unwrap();
    assert_eq!(store.sessions().unwrap()[0].id, row.id);
    assert_eq!(store.persisted_session_id(row.id).unwrap(), id);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(!has_table(&store.conn, "native_sessions").unwrap());
}

fn saved(store: &Store, blocks: Value) -> (i64, String) {
    let original = "existing-session-uuid";
    store.conn.execute("INSERT INTO sessions(id,cwd,harness,model,model_settings,runtime_mode,title,provider_session_id,
        blocks_json,created_at,updated_at,has_user_message,provider_account_id)
        VALUES(?1,'/project','codex','codex:model-one','{\"reasoningEffort\":\"high\",\"futureSetting\":\"keep\"}',
        'auto-accept-edits','Original title','provider-thread',?2,100,200,1,'account-original')",
        params![original,blocks.to_string()]).unwrap();
    let session = store
        .sessions()
        .unwrap()
        .into_iter()
        .find(|s| store.persisted_session_id(s.id).unwrap() == original)
        .unwrap();
    (session.id, original.into())
}

#[test]
fn desktop_model_and_effort_decode_and_round_trip_without_rewriting_the_title() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, source) = saved(&store, json!([]));
    store.conn.execute(
        "UPDATE sessions SET model='codex:gpt-6.1-sol',model_settings=?2,title='codex · Fix sidebar' WHERE id=?1",
        params![source, r#"{"reasoningEffort":"xhigh","serviceTier":"default"}"#],
    ).unwrap();
    let mut settings = store.agent_settings(id).unwrap().unwrap();
    assert_eq!(settings.model.as_deref(), Some("gpt-6.1-sol"));
    assert_eq!(settings.effort.as_deref(), Some("xhigh"));
    settings.effort = Some("high".into());
    store.save_agent_settings(id, &settings).unwrap();
    let saved = store.agent_settings(id).unwrap().unwrap();
    assert_eq!(saved.model, settings.model);
    assert_eq!(saved.effort, settings.effort);
    let (model, title, controls): (String, String, String) = store
        .conn
        .query_row(
            "SELECT model,title,model_settings FROM sessions WHERE id=?1",
            [&source],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(model, "codex:gpt-6.1-sol");
    assert_eq!(title, "codex · Fix sidebar");
    let controls: Value = parse(&controls).unwrap();
    assert_eq!(controls["reasoningEffort"], "high");
    assert_eq!(controls["serviceTier"], "default");
}

#[test]
fn writes_are_visible_in_desktop_tables_and_preserve_rich_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let mut store = Store::open_monocode(&path).unwrap();
    let original = json!([
        {"id":"prompt","role":"user","text":"Original 🙂","startedAt":100,
            "attachments":[{"id":"a","path":"/image.png","mimeType":"image/png","kind":"image","size":50}],
            "turnModel":{"harness":"codex","id":"codex:model-one","name":"Model"},
            "futureMetadata":{"keep":[1,2,3]}},
        {"id":"hidden","role":"user","text":"Internal","internal":true,"unknown":"preserve"},
        {"id":"image","role":"image","text":"","image":{"path":"/generated.png","future":"keep"}},
        {"id":"tool","role":"tool","text":"Read file","tool":{"callId":"call","kind":"read","title":"Read file",
            "status":"completed","detail":"🙂".repeat(30000),"preview":{"path":"/source.rs"},"futureToolField":[1,2]}},
        {"id":"reply","role":"assistant","text":"Original reply","artifactCards":[{"id":"document","future":true}]}
    ]);
    let (id, source) = saved(&store, original.clone());
    let mut t = store.load(id).unwrap();
    let from = t.rows.len();
    t.begin("user");
    t.append("New turn");
    t.begin("assistant");
    t.append("New reply");
    store.write_rows(id, from, &t.rows[from..]).unwrap();
    let raw: String = store
        .conn
        .query_row(
            "SELECT blocks_json FROM sessions WHERE id=?1",
            [&source],
            |r| r.get(0),
        )
        .unwrap();
    let blocks: Vec<Value> = parse(&raw).unwrap();
    assert_eq!(&blocks[..5], original.as_array().unwrap());
    assert_eq!(blocks[5]["role"], "user");
    assert_eq!(blocks[6]["text"], "New reply");
    t.append(" continued");
    store
        .write_rows(id, t.rows.len() - 1, &t.rows[t.rows.len() - 1..])
        .unwrap();
    let blocks = store.shared_blocks(id).unwrap();
    assert_eq!(blocks[6]["text"], "New reply continued");
    assert_eq!(&blocks[..5], original.as_array().unwrap());
    store.title(id, "Renamed").unwrap();
    store.set_pinned(&[id], true).unwrap();
    store.set_archived(id, true).unwrap();
    let mut settings = store.agent_settings(id).unwrap().unwrap();
    assert_eq!(settings.account.id, "account-original");
    assert_eq!(settings.model.as_deref(), Some("model-one"));
    settings.effort = Some("low".into());
    store.save_agent_settings(id, &settings).unwrap();
    let (title,pinned,archived,controls,provider,model):(String,bool,bool,String,String,String)=store.conn.query_row(
        "SELECT title,pinned,archived,model_settings,provider_session_id,model FROM sessions WHERE id=?1",[&source],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).unwrap();
    assert_eq!(title, "Renamed");
    assert!(pinned && archived);
    assert_eq!(provider, "provider-thread");
    assert_eq!(model, "codex:model-one");
    let controls: Value = parse(&controls).unwrap();
    assert_eq!(controls["futureSetting"], "keep");
    assert_eq!(controls["reasoningEffort"], "low");
    drop(store);
    let store = Store::open_monocode(&path).unwrap();
    assert_eq!(store.persisted_session_id(id).unwrap(), source);
    assert_eq!(
        store
            .load(id)
            .unwrap()
            .rows
            .iter()
            .filter(|r| r.first && r.role == "user")
            .count(),
        2
    );
}

#[test]
fn concurrent_desktop_changes_are_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let mut store = Store::open_monocode(&path).unwrap();
    let (id, source) = saved(&store, json!([{"id":"u","role":"user","text":"Original"}]));
    let t = store.load(id).unwrap();
    let other = Connection::open(&path).unwrap();
    let changed = json!([{"id":"u","role":"user","text":"Edited in desktop","futureField":42}]);
    other
        .execute(
            "UPDATE sessions SET blocks_json=?2 WHERE id=?1",
            params![source, changed.to_string()],
        )
        .unwrap();
    let error = store.write_rows(id, 0, &t.rows).unwrap_err();
    assert!(error.contains("changed in another window"));
    assert_eq!(
        store.shared_blocks(id).unwrap(),
        changed.as_array().unwrap().clone()
    );
    assert!(store.save_follow_ups(id, &Default::default()).is_err());
}

#[test]
fn configuring_the_same_provider_preserves_its_resume_id() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _) = saved(&store, json!([]));
    let settings = store.agent_settings(id).unwrap().unwrap();
    store.configure_agent(id, "codex", &settings).unwrap();
    assert_eq!(
        store.sessions().unwrap()[0].provider_id.as_deref(),
        Some("provider-thread")
    );
    store
        .reset_provider_id_if(id, Some("another-thread"))
        .unwrap();
    assert_eq!(
        store.sessions().unwrap()[0].provider_id.as_deref(),
        Some("provider-thread")
    );
    store.change_provider(id, "claude").unwrap();
    assert_eq!(store.sessions().unwrap()[0].provider, "claude");
    assert!(store.sessions().unwrap()[0].provider_id.is_none());
}

#[test]
fn concurrent_queue_changes_are_preserved_and_transaction_is_rolled_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let store = Store::open_monocode(&path).unwrap();
    let (id, source) = saved(&store, json!([]));
    let mut state = store.follow_ups(id).unwrap();
    state.revision += 1;
    let other = Connection::open(&path).unwrap();
    let queued = json!([{"id":"desktop-message","text":"Keep this","future":true}]).to_string();
    other
        .execute(
            "UPDATE sessions SET queued_messages_json=?2 WHERE id=?1",
            params![source, queued],
        )
        .unwrap();
    assert!(store
        .save_follow_ups(id, &state)
        .unwrap_err()
        .contains("queue changed"));
    let raw: String = other
        .query_row(
            "SELECT queued_messages_json FROM sessions WHERE id=?1",
            [&source],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw, queued);
    // The failed save releases its transaction and permits a fresh load/save.
    let mut fresh = store.follow_ups(id).unwrap();
    fresh.revision += 1;
    store.save_follow_ups(id, &fresh).unwrap();
    assert_eq!(store.follow_ups(id).unwrap().messages[0].text, "Keep this");
}

#[test]
fn drafts_queues_and_receipts_keep_desktop_metadata_and_do_not_replay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let mut store = Store::open_monocode(&path).unwrap();
    let (id, source) = saved(
        &store,
        json!([
            {"id":"u","role":"user","text":"Sent"},
            {"id":"draft","role":"user","text":"Unsent","draft":true,"futureDraft":"keep"}
        ]),
    );
    let queued = json!([{"id":"queued","text":"Next","attachments":[{"id":"image","path":"/image.png","future":"keep"}],"futureQueue":true}]);
    store
        .conn
        .execute(
            "UPDATE sessions SET queued_messages_json=?2,is_draft=1 WHERE id=?1",
            params![source, queued.to_string()],
        )
        .unwrap();
    let mut t = store.load(id).unwrap();
    let mut state = store.follow_ups(id).unwrap();
    assert!(state.paused);
    assert_eq!(state.messages.len(), 1);
    assert_eq!(state.draft.as_ref().unwrap().text, "Unsent");
    state.messages[0].text = "Edited queued text".into();
    state.revision += 1;
    store.save_follow_ups(id, &state).unwrap();
    let raw: String = store
        .conn
        .query_row(
            "SELECT queued_messages_json FROM sessions WHERE id=?1",
            [&source],
            |r| r.get(0),
        )
        .unwrap();
    let queue: Value = parse(&raw).unwrap();
    assert_eq!(queue[0]["futureQueue"], true);
    assert_eq!(queue[0]["attachments"], queued[0]["attachments"]);
    assert_eq!(store.shared_blocks(id).unwrap()[1]["futureDraft"], "keep");
    let from = t.begin("user");
    t.append("Edited queued text");
    store
        .write_rows_with_message(id, from, &t.rows[from..], Some("queued"))
        .unwrap();
    drop(store);
    let store = Store::open_monocode(&path).unwrap();
    assert!(store.follow_ups(id).unwrap().messages.is_empty());
    let raw: String = store
        .conn
        .query_row(
            "SELECT queued_messages_json FROM sessions WHERE id=?1",
            [&source],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw, "[]");
    assert_eq!(
        store
            .setting(&format!("mono-delivered:{id}:queued"))
            .unwrap(),
        Some("1".into())
    );
}

#[test]
fn notes_reminders_search_and_read_only_connections_use_the_same_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let mut store = Store::open_monocode(&path).unwrap();
    let (id, source) = saved(
        &store,
        json!([{"id":"u","role":"user","text":"A searchable message"}]),
    );
    store.conn.execute("INSERT INTO notes(id,slug,title,body,tags_json,source_session_id,source_cwd,created_at,updated_at,artifact_kind)
        VALUES('existing-note','stable-slug','Note','Body','[\"tag\"]',?1,'/project',1,2,'document')",[&source]).unwrap();
    let mut note = store.notes().unwrap().pop().unwrap();
    assert_eq!(note.source_session, id);
    note.body = "Edited note".into();
    store.save_note(&note).unwrap();
    let (slug, body, kind): (String, String, String) = store
        .conn
        .query_row(
            "SELECT slug,body,artifact_kind FROM notes WHERE id='existing-note'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (slug.as_str(), body.as_str(), kind.as_str()),
        ("stable-slug", "Edited note", "document")
    );
    store.set_reminders(&[id], 1000).unwrap();
    let source_reminder: String = store
        .conn
        .query_row("SELECT session_id FROM session_reminders", [], |r| r.get(0))
        .unwrap();
    assert_eq!(source_reminder, source);
    assert_eq!(store.take_due_reminders(2000).unwrap().len(), 1);
    assert!(store.take_due_reminders(2000).unwrap().is_empty());
    let reader = store.search_reader().unwrap().unwrap();
    let (hits, _) = reader
        .search_sessions(
            "searchable",
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .unwrap();
    assert!(!hits.is_empty());
    assert!(reader.title(id, "Must not write").is_err());
    store.delete(id).unwrap();
    assert_eq!(
        store
            .conn
            .query_row("SELECT count(*) FROM sessions WHERE id=?1", [source], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert!(store.reminders().unwrap().is_empty());
}

#[test]
fn history_revision_is_fixed_size_and_covers_original_rich_metadata() {
    assert_eq!(std::mem::size_of::<HistoryRevision>(), 32);
    let blocks = vec![
        json!({"id":"u","role":"user","text":"same", "future":{"attachment":"x".repeat(1_000_000)}}),
    ];
    let revision = HistoryRevision::of(&blocks);
    assert!(revision.matches(&blocks));
    let mut changed = blocks.clone();
    changed[0]["future"]["attachment"] = json!("another source attachment");
    assert!(!revision.matches(&changed));
    assert!(!revision.matches(&[]));
}

#[test]
fn history_revision_ignores_object_key_order_and_source_whitespace() {
    let first: Vec<Value> =
        parse(r#"[{"id":"u","text":"same","future":{"a":1,"b":true}}]"#).unwrap();
    let second: Vec<Value> =
        parse(r#"[ { "future": {"b": true, "a": 1}, "text": "same", "id": "u" } ]"#).unwrap();
    assert_eq!(first, second);
    assert_eq!(HistoryRevision::of(&first), HistoryRevision::of(&second));
    let arrays = vec![json!(["a", "bc"])];
    assert_ne!(
        HistoryRevision::of(&arrays),
        HistoryRevision::of(&[json!(["ab", "c"])])
    );
}

#[test]
fn equivalent_desktop_json_can_be_saved_without_losing_rich_source_fields() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, original) = saved(
        &store,
        json!([{"id":"u","role":"user","text":"Original","future":{"x":42}}]),
    );
    let history = store.load(id).unwrap();
    store
        .conn
        .execute(
            "UPDATE sessions SET blocks_json=?2 WHERE id=?1",
            params![
                original,
                r#"[ { "future": {"x": 42}, "text": "Original", "role": "user", "id": "u" } ]"#
            ],
        )
        .unwrap();
    store.write_rows(id, 0, &history.rows).unwrap();
    assert_eq!(
        store.shared_blocks(id).unwrap()[0]["future"],
        json!({"x":42})
    );
    assert_eq!(store.shared.as_ref().unwrap().snapshots.borrow().len(), 1);
}

#[test]
fn history_revision_keeps_numeric_types_and_normalizes_float_zero() {
    let negative = vec![json!(-0.0)];
    let positive = vec![json!(0.0)];
    assert_eq!(negative, positive);
    assert_eq!(
        HistoryRevision::of(&negative),
        HistoryRevision::of(&positive)
    );
    assert_ne!(
        HistoryRevision::of(&positive),
        HistoryRevision::of(&[json!(0)])
    );
}

#[test]
fn working_dirs_cover_every_row_even_the_ones_the_sidebar_hides() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    store.conn.execute_batch("CREATE TABLE orchestration_workers(session_id TEXT PRIMARY KEY, lead_id TEXT NOT NULL)").unwrap();
    for (id, cwd, worktree, removed) in [
        ("plain", "/project", None, 0),
        ("worker", "/project", Some("/wt/worker"), 0),
        ("hidden", "/project", Some("/wt/hidden"), 0),
        ("inbox", "/project", Some("/wt/inbox"), 0),
        ("gone", "/project", Some("/wt/gone"), 1),
        ("blank", "/project", Some(""), 0),
    ] {
        store.conn.execute("INSERT INTO sessions(id,cwd,harness,model,runtime_mode,title,blocks_json,created_at,updated_at,has_user_message,sidebar_hidden,worktree_cwd,worktree_removed) VALUES(?1,?2,'codex','codex:model','supervised',?1,'[]',1,2,1,?5,?3,?4)", params![id, cwd, worktree, removed, id == "hidden"]).unwrap();
    }
    store
        .conn
        .execute(
            "INSERT INTO orchestration_workers VALUES('worker','plain')",
            [],
        )
        .unwrap();
    store
        .conn
        .execute("UPDATE sessions SET inbox_ask='ask' WHERE id='inbox'", [])
        .unwrap();

    let listed: HashSet<_> = store
        .sessions()
        .unwrap()
        .into_iter()
        .map(|s| s.cwd)
        .collect();
    assert_eq!(listed.len(), 1, "the sidebar view leaves most rows out");
    let mut dirs: Vec<_> = store
        .working_dirs()
        .unwrap()
        .into_iter()
        .map(|d| d.1)
        .collect();
    dirs.sort();
    assert_eq!(
        dirs,
        [
            "/project",
            "/project",
            "/wt/hidden",
            "/wt/inbox",
            "/wt/worker"
        ]
    );
}

#[test]
fn working_dirs_of_a_plain_store_prefer_the_worktree_and_skip_removed_ones() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let (a, b, c) = (
        store.create("codex", "/project").unwrap(),
        store.create("codex", "/project").unwrap(),
        store.create("codex", "/other").unwrap(),
    );
    for (session, worktree, removed) in [(&a, "/wt/a", false), (&b, "/wt/b", true)] {
        let settings = crate::agent::Settings {
            worktree_cwd: Some(worktree.into()),
            worktree_removed: removed,
            ..Default::default()
        };
        store.save_agent_settings(session.id, &settings).unwrap();
    }
    let mut dirs = store.working_dirs().unwrap();
    dirs.sort();
    assert_eq!(
        dirs,
        [(a.id, "/wt/a".to_string()), (c.id, "/other".to_string())]
    );
}

#[test]
fn codex_side_thread_ids_follow_the_thread_or_session_harness() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (session, _) = saved(
        &store,
        json!([
            {"id":"u1","role":"user","text":"Q","btwThreads":[
                {"id":"a","providerThreadId":"inherits"},
                {"id":"b","harness":"codex","providerThreadId":"explicit"},
                {"id":"c","harness":"claude","providerThreadId":"other-cli"},
                {"id":"d"}
            ]},
            {"id":"a1","role":"assistant","text":"A"}
        ]),
    );

    assert_eq!(
        store.codex_side_thread_ids(session, "codex").unwrap(),
        ["inherits", "explicit"]
    );
    assert_eq!(
        store.codex_side_thread_ids(session, "claude").unwrap(),
        ["explicit"]
    );
    let plain = Store::open(Path::new(":memory:")).unwrap();
    assert!(plain.codex_side_thread_ids(1, "codex").unwrap().is_empty());
}

#[test]
fn existing_side_questions_import_their_exact_source_bound_without_writes() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let thread = json!({
        "id":"saved-side", "sourceEndBlockId":"answer", "createdAt":30, "updatedAt":40,
        "status":"error", "harness":"claude", "model":"claude:claude-opus-4-6",
        "modelSettings":{"reasoningEffort":"high","futureSetting":"preserved"},
        "providerThreadId":"original-provider-side-id", "error":"Saved failure", "futureField":42,
        "messages":[
            {"id":"side-question","role":"user","text":"Why that choice?","createdAt":31},
            {"id":"side-answer","role":"assistant","text":"Fallback answer","createdAt":32,
                "blocks":[{"id":"rich-side-answer","role":"assistant","text":"Rich side answer"}]}
        ]
    });
    let original = json!([
        {"id":"question","role":"user","text":"Main question","btwThreads":[thread.clone(),
            {"id":"missing-bound","sourceEndBlockId":"absent","messages":[]},
            {"id":"future-bound","sourceEndBlockId":"later-answer","messages":[]}]},
        {"id":"private","role":"reasoning","text":"Private main reasoning"},
        {"id":"hidden","role":"assistant","text":"Internal instruction","internal":true},
        {"id":"answer","role":"assistant","text":"Original main answer"},
        {"id":"later-question","role":"user","text":"Later question"},
        {"id":"later-answer","role":"assistant","text":"Later answer"}
    ]);
    let (session, source) = saved(&store, original.clone());
    let schema: i64 = store
        .conn
        .query_row("PRAGMA schema_version", [], |row| row.get(0))
        .unwrap();
    let imported = store.desktop_side_threads(session).unwrap();
    assert_eq!(imported.len(), 1);
    let imported = &imported[0];
    assert_eq!(imported.id, "saved-side");
    assert_eq!(imported.provider, "claude");
    assert_eq!(imported.model.as_deref(), Some("claude-opus-4-6"));
    assert_eq!(imported.model_settings["futureSetting"], "preserved");
    assert_eq!(imported.status, "error");
    assert_eq!(imported.error.as_deref(), Some("Saved failure"));
    assert_eq!(imported.original, thread);
    assert_eq!(imported.rows[0].sent_at, Some(31));
    assert_eq!(
        imported
            .rows
            .iter()
            .map(|row| row.text.as_str())
            .collect::<String>(),
        "Why that choice?Rich side answer"
    );
    assert!(imported.snapshot.contains("Original main answer"));
    assert!(!imported.snapshot.contains("Later answer"));
    assert!(!imported.snapshot.contains("Private main reasoning"));
    assert!(!imported.snapshot.contains("Internal instruction"));
    let after: String = store
        .conn
        .query_row(
            "SELECT blocks_json FROM sessions WHERE id=?1",
            [&source],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(parse::<Value>(&after).unwrap(), original);
    assert_eq!(
        store
            .conn
            .query_row("PRAGMA schema_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        schema
    );
    assert!(store.setting(&format!("btw:{session}")).unwrap().is_none());
}

#[test]
fn desktop_turn_receipts_restore_exact_model_timing_metrics_and_projected_offsets() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let source = json!([
        {"id":"hidden","role":"system","text":"","future":true},
        {"id":"first","role":"user","text":"Saved prompt","sentAt":90,"startedAt":100,
         "durationMs":9500,"providerTurnId":"provider-turn",
         "turnModel":{"harness":"claude","id":"claude:old-model","name":"Saved Model","future":true},
         "turnMetrics":{"inputTokens":100,"outputTokens":20,"cacheReadTokens":40,"cacheHitPercent":40,"future":1},
         "noteCard":{"id":"note-one","title":"Saved context"}},
        {"id":"answer","role":"assistant","text":"Saved answer"},
        {"id":"second","role":"user","text":"Completion","internal":true,"startedAt":20000,"durationMs":0,
         "turnModel":{"harness":"codex","id":"codex:actual-model","name":"Actual Model"}},
        {"id":"reply","role":"assistant","text":"Done"},
        {"id":"legacy","role":"user","text":"Unknown old model"},
        {"id":"legacy-answer","role":"assistant","text":"Old answer"}
    ]);
    let (id, original) = saved(&store, source.clone());
    let raw: String = store
        .conn
        .query_row(
            "SELECT blocks_json FROM sessions WHERE id=?1",
            [&original],
            |row| row.get(0),
        )
        .unwrap();
    let history = store.load(id).unwrap();
    let settings = store.agent_settings(id).unwrap().unwrap();
    let first = history
        .rows
        .iter()
        .rposition(|row| row.role == "user" && row.text == "Saved prompt")
        .unwrap()
        + 1;
    let second = history
        .rows
        .iter()
        .position(|row| row.role == "mono-system")
        .unwrap()
        + 1;
    assert!(
        second > 3,
        "hidden note metadata contributes to row offsets"
    );
    let receipt = &settings.turns[&first];
    assert_eq!(receipt.provider, "claude");
    assert_eq!(receipt.model, "Saved Model");
    assert_eq!(receipt.model_id.as_deref(), Some("claude:old-model"));
    assert_eq!(receipt.provider_turn_id.as_deref(), Some("provider-turn"));
    assert_eq!(receipt.started_at, Some(100));
    assert_eq!(receipt.duration_ms, 9500);
    assert_eq!(receipt.completed_at, Some(9600));
    assert_eq!(receipt.metrics.unwrap().cache_hit_percent, Some(40.));
    assert_eq!(receipt.metrics.unwrap().cache_write_tokens, 0);
    assert_eq!(
        history.rows[first - 1].sent_at,
        Some(90),
        "send and start times remain distinct"
    );
    assert!(
        settings.turns[&second].has_duration(),
        "measured zero is present"
    );
    assert_eq!(settings.turns[&second].completed_at, Some(20000));
    assert_eq!(
        settings.turns.len(),
        2,
        "legacy model/time are not fabricated from the current picker"
    );
    assert_eq!(
        store.shared_blocks(id).unwrap(),
        source.as_array().unwrap().clone()
    );
    assert_eq!(
        store
            .conn
            .query_row(
                "SELECT blocks_json FROM sessions WHERE id=?1",
                [&original],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        raw,
        "reading metadata never rewrites source JSON"
    );
}

#[test]
fn fresh_native_turn_receipts_persist_source_fields_without_changing_saved_provenance() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let session = store.create("codex", "/project").unwrap();
    let mut transcript = Transcript::default();
    let prompt = transcript.begin("user");
    transcript.rows[prompt].sent_at = Some(100);
    transcript.append("New request");
    let turn = transcript.begin("assistant");
    transcript.append("Answer");
    store.write_rows(session.id, 0, &transcript.rows).unwrap();
    let mut settings = store.agent_settings(session.id).unwrap().unwrap();
    settings.turns.insert(
        turn,
        crate::agent::TurnInfo {
            provider: "codex".into(),
            model: "Chosen Model".into(),
            started_at: Some(100),
            ..Default::default()
        },
    );
    store.save_agent_settings(session.id, &settings).unwrap();
    let initial = store.shared_blocks(session.id).unwrap();
    assert_eq!(initial[0]["startedAt"], 100);
    assert!(
        initial[0]["durationMs"].is_null(),
        "a live turn has no invented duration"
    );
    let receipt = settings.turns.get_mut(&turn).unwrap();
    receipt.model_id = Some("actual-model".into());
    receipt.provider_turn_id = Some("provider-turn".into());
    receipt.duration_ms = 5000;
    receipt.duration_known = true;
    receipt.completed_at = Some(5100);
    receipt.metrics = Some(crate::agent::TurnMetrics {
        input_tokens: 25,
        output_tokens: 10,
        ..Default::default()
    });
    store.save_agent_settings(session.id, &settings).unwrap();
    let source = store.shared_blocks(session.id).unwrap();
    assert_eq!(
        source[0]["turnModel"],
        json!({"harness":"codex","id":"codex:actual-model","name":"Chosen Model"})
    );
    assert_eq!(source[0]["providerTurnId"], "provider-turn");
    assert_eq!(source[0]["durationMs"], 5000);
    assert_eq!(source[0]["turnMetrics"]["outputTokens"], 10);
    let restored = store.agent_settings(session.id).unwrap().unwrap();
    assert_eq!(restored.turns[&turn].completed_at, Some(5100));
    assert_eq!(store.load(session.id).unwrap().rows, transcript.rows);
    settings.model = Some("new-picker-value".into());
    settings.turns.get_mut(&turn).unwrap().model = "Wrong later picker".into();
    store.save_agent_settings(session.id, &settings).unwrap();
    assert_eq!(
        store.shared_blocks(session.id).unwrap(),
        source,
        "existing source turn provenance is immutable"
    );
    assert_eq!(
        store.agent_settings(session.id).unwrap().unwrap().turns[&turn].model,
        "Chosen Model"
    );
}

#[test]
fn indexed_mono_turn_receipts_restore_and_save_in_the_original_block_table() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, original) = saved(&store, json!([]));
    let schema = LEGACY_MONO_TRANSCRIPTS_SCHEMA;
    store
        .conn
        .execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS mono_transcripts ({schema}"
        ))
        .unwrap();
    store
        .conn
        .execute("INSERT INTO mono_transcripts VALUES(?1)", [&original])
        .unwrap();
    let source = vec![
        json!({"id":"mono-prompt","role":"user","text":"Saved Mono","startedAt":100,"durationMs":7000,
          "turnModel":{"harness":"codex","id":"codex:model","name":"Saved Model"},"future":{"keep":true}}),
        json!({"id":"mono-answer","role":"assistant","text":"Done"}),
    ];
    store.shared_store_blocks(id, &source).unwrap();
    let mut transcript = store.load(id).unwrap();
    assert_eq!(
        store.agent_settings(id).unwrap().unwrap().turns[&1].model,
        "Saved Model"
    );
    let start = transcript.begin("mono-system");
    transcript.rows[start].sent_at = Some(9000);
    transcript.append("Follow up");
    let turn = transcript.begin("assistant");
    transcript.append("New report");
    store
        .write_rows(id, start, &transcript.rows[start..])
        .unwrap();
    let mut settings = store.agent_settings(id).unwrap().unwrap();
    settings.turns.insert(
        turn,
        crate::agent::TurnInfo {
            provider: "claude".into(),
            model: "New Model".into(),
            model_id: Some("new-model".into()),
            started_at: Some(9000),
            duration_ms: 2000,
            duration_known: true,
            ..Default::default()
        },
    );
    store.save_agent_settings(id, &settings).unwrap();
    assert_eq!(store.shared_blocks(id).unwrap()[0], source[0]);
    assert_eq!(store.shared_blocks(id).unwrap()[2]["durationMs"], 2000);
    assert_eq!(
        store.agent_settings(id).unwrap().unwrap().turns[&turn].completed_at,
        Some(11000)
    );
    assert_eq!(store.load(id).unwrap().rows, transcript.rows);
    assert_eq!(
        store
            .conn
            .query_row(
                "SELECT blocks_json FROM sessions WHERE id=?1",
                [&original],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "[]"
    );
}

#[test]
fn fresh_receipt_preserves_the_matching_desktop_model_id_spelling() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, original) = saved(&store, json!([]));
    store
        .conn
        .execute(
            "UPDATE sessions SET harness='claude',model='claude:sonnet-4.6' WHERE id=?1",
            [&original],
        )
        .unwrap();
    let mut transcript = Transcript::default();
    transcript.begin("user");
    transcript.append("New request");
    let turn = transcript.begin("assistant");
    store.write_rows(id, 0, &transcript.rows).unwrap();
    let mut settings = store.agent_settings(id).unwrap().unwrap();
    settings.turns.insert(
        turn,
        crate::agent::TurnInfo {
            provider: "claude".into(),
            model: "Sonnet 4.6".into(),
            model_id: Some("claude-sonnet-4-6".into()),
            started_at: transcript.rows[0].sent_at,
            ..Default::default()
        },
    );
    store.save_agent_settings(id, &settings).unwrap();
    assert_eq!(
        store.shared_blocks(id).unwrap()[0]["turnModel"]["id"],
        "claude:sonnet-4.6"
    );
}
#[test]
fn desktop_steers_restore_the_original_turn_without_needing_model_metadata() {
    let turns = project_turns(&[
        json!({"id":"first","role":"user","text":"what","startedAt":100}),
        json!({"id":"progress","role":"assistant","text":"Opening thought"}),
        json!({"id":"steer","role":"user","text":"is","sentAt":110}),
        json!({"id":"answer","role":"assistant","text":"Final answer"}),
        json!({"id":"next","role":"user","text":"Next turn","startedAt":200}),
    ])
    .unwrap();
    assert_eq!(turns[&1].joined_turn, None);
    assert_eq!(turns[&3].joined_turn, Some(1));
    assert_eq!(turns[&5].joined_turn, None);
}

fn listed(store: &Store, id: i64) -> Session {
    store
        .sessions()
        .unwrap()
        .into_iter()
        .find(|s| s.id == id)
        .unwrap()
}
fn has_user_message(store: &Store, id: i64) -> bool {
    store
        .conn
        .query_row(
            "SELECT has_user_message FROM sessions WHERE id=?1",
            [store.persisted_session_id(id).unwrap()],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn old_desktop_terminal_rows_stay_listed_and_open_as_chats() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    for (id, surface, provider_id, listed_row) in [
        ("tauri-tui", Some("tui"), Some("conv-1"), true),
        ("tauri-chat", Some("chat"), None, false),
        ("legacy", None, None, false),
    ] {
        store.conn.execute("INSERT INTO sessions(id,cwd,harness,model,runtime_mode,title,blocks_json,created_at,updated_at,has_user_message,surface,provider_session_id) VALUES(?1,'/p','claude','claude:default','supervised',?1,'[]',1,2,?4,?2,?3)",
            params![id, surface, provider_id, listed_row]).unwrap();
    }
    let sessions = store.sessions().unwrap();
    let find = |title: &str| sessions.iter().find(|s| s.title == title).unwrap();
    assert!(find("tauri-tui").has_messages);
    assert_eq!(find("tauri-tui").provider_id.as_deref(), Some("conv-1"));
    assert!(!find("tauri-chat").has_messages);
    assert!(!find("legacy").has_messages);
    // The old terminal row stores blocks like any chat, and the saved `surface` stays untouched.
    let id = find("tauri-tui").id;
    let blocks = [json!({"id":"b","role":"user","text":"hi"})];
    store.shared_store_blocks(id, &blocks).unwrap();
    assert_eq!(store.shared_blocks(id).unwrap().len(), 1);
    assert!(has_user_message(&store, id));
    assert!(listed(&store, id).has_messages);
    // A new session is created without a surface.
    let created = store.create("claude", "/p").unwrap();
    let raw: Option<String> = store
        .conn
        .query_row(
            "SELECT surface FROM sessions WHERE id=?1",
            [store.persisted_session_id(created.id).unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw, None);
}

#[test]
fn an_old_desktop_terminal_row_stays_listed_after_its_draft_is_discarded() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    store.conn.execute("INSERT INTO sessions(id,cwd,harness,model,runtime_mode,title,blocks_json,created_at,updated_at,has_user_message,surface,provider_session_id) VALUES('old','/p','claude','claude:default','supervised','old','[]',1,2,1,'tui','conv-1')", []).unwrap();
    let id = store
        .sessions()
        .unwrap()
        .iter()
        .find(|s| s.title == "old")
        .unwrap()
        .id;
    // Saving a draft and then discarding it stores no blocks and clears `has_user_message`.
    store.shared_store_blocks(id, &[]).unwrap();
    assert!(!has_user_message(&store, id));
    let row = listed(&store, id);
    assert!(row.has_messages);
    assert_eq!(row.provider_id.as_deref(), Some("conv-1"));
    // A blank chat, and a terminal row with no conversation id, stay unlisted.
    let chat = store.create("claude", "/p").unwrap();
    assert!(!listed(&store, chat.id).has_messages);
    store.conn.execute("INSERT INTO sessions(id,cwd,harness,model,runtime_mode,title,blocks_json,created_at,updated_at,has_user_message,surface,provider_session_id) VALUES('bare','/p','claude','claude:default','supervised','bare','[]',1,2,0,'tui',NULL)", []).unwrap();
    let bare = store
        .sessions()
        .unwrap()
        .iter()
        .find(|s| s.title == "bare")
        .unwrap()
        .id;
    assert!(!listed(&store, bare).has_messages);
}

#[test]
fn a_steer_with_an_earlier_turns_start_still_joins_the_running_turn() {
    // Saved by a receipt keyed to the wrong row: the steer carried a start
    // from before it was sent, and reopening split it from its turn.
    let turns = project_turns(&[
        json!({"id":"old","role":"user","text":"merge it","sentAt":500,"startedAt":500}),
        json!({"id":"done","role":"assistant","text":"Merged"}),
        json!({"id":"first","role":"user","text":"windows fails","sentAt":1_000_000,"startedAt":1_000_000}),
        json!({"id":"work","role":"assistant","text":"Checking"}),
        json!({"id":"steer","role":"user","text":"is it the pr","sentAt":1_017_000,"startedAt":500}),
        json!({"id":"answer","role":"assistant","text":"Shared test code"}),
    ])
    .unwrap();
    assert_eq!(turns[&5].joined_turn, Some(3));
    assert_eq!(turns[&5].started_at, None);
}

mod transcript_index {
    use super::*;
    use std::sync::{atomic::AtomicBool, Arc};

    fn put(store: &Store, id: &str, title: &str, blocks: Value, updated: i64) {
        store
            .conn
            .execute(
                "INSERT INTO sessions(id,cwd,harness,model,model_settings,runtime_mode,title,blocks_json,created_at,updated_at,has_user_message)
                 VALUES(?1,'/project','codex','codex:m','{}','auto-accept-edits',?2,?3,100,?4,1)",
                params![id, title, blocks.to_string(), updated],
            )
            .unwrap();
    }
    fn run(store: &Store, query: &str) -> Vec<crate::search::Hit> {
        let (hits, _) = store
            .search_sessions(query, Arc::new(AtomicBool::new(false)))
            .unwrap();
        hits
    }
    type Summary = (
        Vec<(String, String, Vec<std::ops::Range<usize>>, i64)>,
        bool,
    );
    /// Hits in returned order, plus the truncation flag.
    fn summary(store: &Store, query: &str) -> Summary {
        let (hits, truncated) = store
            .search_sessions(query, Arc::new(AtomicBool::new(false)))
            .unwrap();
        (
            hits.iter()
                .map(|h| (h.id.clone(), h.title.clone(), h.highlights.clone(), h.score))
                .collect(),
            truncated,
        )
    }
    fn loads() -> usize {
        super::super::index_search::LOADS.with(|l| l.get())
    }
    fn fixture(store: &Store) {
        put(
            store,
            "a",
            "Alpha",
            json!([
                {"id":"1","role":"user","text":"deploy the zebra service"},
                {"id":"2","role":"assistant","text":"Done with ZEBRA, 100%_literal \"quoted\" AND OR *"},
                {"id":"3","role":"reasoning","text":"zebra private thoughts"},
                {"id":"4","role":"tool","text":"Run","tool":{"callId":"c","kind":"execute","title":"Run ls","status":"completed","detail":"output mentions giraffe"}}
            ]),
            200,
        );
        put(
            store,
            "b",
            "Zebra notes",
            json!([{"id":"1","role":"user","text":"café au lait and zebra"}]),
            300,
        );
    }
    fn file_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_monocode(&dir.path().join("monocode.db")).unwrap();
        (dir, store)
    }
    fn indexed_rows(dir: &tempfile::TempDir) -> i64 {
        Connection::open(dir.path().join("monocode.db.search.sqlite3"))
            .unwrap()
            .query_row("SELECT count(*) FROM rows", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn transcript_text_is_found_through_the_index_and_titles_rank_first() {
        let (dir, store) = file_store();
        fixture(&store);
        let reader = store.search_reader().unwrap().unwrap();
        let hits = run(&reader, "zebra");
        assert!(dir.path().join("monocode.db.search.sqlite3").exists());
        // Reasoning rows are not searchable: one hit per message that matches.
        let messages = hits.iter().filter(|h| h.id.starts_with("message:")).count();
        assert_eq!(messages, 3);
        let grouped = crate::search::grouped(hits, crate::search::Scope::Conversations);
        assert!(matches!(
            grouped[0].target,
            crate::search::Target::Conversation(_)
        ));
        assert!(matches!(
            grouped[1].target,
            crate::search::Target::Message { .. }
        ));
    }

    #[test]
    fn a_session_with_no_message_is_not_found_by_its_title() {
        let (_dir, store) = file_store();
        fixture(&store);
        // A composer's hidden draft session has a title and no message.
        put(&store, "draft", "Zebra draft", json!([]), 400);
        store
            .conn
            .execute(
                "UPDATE sessions SET has_user_message=0, sidebar_hidden=1 WHERE id='draft'",
                [],
            )
            .unwrap();
        let hits = run(&store.search_reader().unwrap().unwrap(), "zebra");
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|h| h.title != "Zebra draft"), "{hits:?}");
    }

    #[test]
    fn archived_and_empty_visible_sessions_are_still_found_by_title() {
        let (_dir, store) = file_store();
        fixture(&store);
        put(&store, "old", "Zebra archived", json!([]), 400);
        put(&store, "blank", "Zebra blank", json!([]), 401);
        store
            .conn
            .execute("UPDATE sessions SET archived=1 WHERE id='old'", [])
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE sessions SET has_user_message=0 WHERE id='blank'",
                [],
            )
            .unwrap();
        let hits = run(&store.search_reader().unwrap().unwrap(), "zebra");
        let titles: Vec<&str> = hits.iter().map(|h| h.title.as_str()).collect();
        assert!(titles.contains(&"Zebra archived"), "{titles:?}");
        assert!(titles.contains(&"Zebra blank"), "{titles:?}");
    }

    #[test]
    fn tool_output_is_searchable() {
        let (_dir, store) = file_store();
        fixture(&store);
        let hits = run(&store.search_reader().unwrap().unwrap(), "giraffe");
        assert_eq!(hits.len(), 1);
        assert!(hits[0].id.ends_with(":3"));
    }

    #[test]
    fn indexed_results_equal_the_direct_scan() {
        let (_dir, indexed) = file_store();
        fixture(&indexed);
        let direct = Store::open_monocode(Path::new(":memory:")).unwrap();
        fixture(&direct);
        let reader = indexed.search_reader().unwrap().unwrap();
        for query in [
            "zebra",
            "ZEBRA",
            "café",
            "CAFÉ AU",
            "giraffe",
            "z",
            "ze",
            "100%_literal",
            "\"quoted\"",
            "\"",
            "AND OR *",
            "zebra svc",
            "  zebra",
            "zebra ",
            "output mentions",
        ] {
            assert_eq!(
                summary(&reader, query),
                summary(&direct, query),
                "query {query:?}"
            );
        }
    }

    #[test]
    fn short_and_special_queries_work() {
        let (_dir, store) = file_store();
        fixture(&store);
        let reader = store.search_reader().unwrap().unwrap();
        assert!(!run(&reader, "ze").is_empty());
        assert!(!run(&reader, "z").is_empty());
        assert_eq!(
            run(&reader, "\"quoted\"")
                .iter()
                .filter(|h| h.id.starts_with("message:"))
                .count(),
            1
        );
        assert!(run(&reader, "NEAR(").is_empty());
        assert!(run(&reader, "zebra\" OR \"").is_empty());
    }

    #[test]
    fn unchanged_sessions_are_not_decoded_again_and_changes_are_picked_up() {
        let (dir, store) = file_store();
        fixture(&store);
        let reader = store.search_reader().unwrap().unwrap();
        let before = loads();
        assert!(!run(&reader, "zebra").is_empty());
        assert_eq!(loads() - before, 2);
        assert!(!run(&reader, "zebra").is_empty());
        assert!(!run(&reader, "giraffe").is_empty());
        assert_eq!(loads() - before, 2);
        assert_eq!(indexed_rows(&dir), 4);

        store
            .conn
            .execute(
                "UPDATE sessions SET blocks_json=?1, updated_at=400 WHERE id='a'",
                [json!([
                    {"id":"1","role":"user","text":"now talking about okapi"},
                    {"id":"2","role":"assistant","text":"sure"}
                ])
                .to_string()],
            )
            .unwrap();
        let reader = store.search_reader().unwrap().unwrap();
        assert_eq!(run(&reader, "okapi").len(), 1);
        assert_eq!(loads() - before, 3);
        assert!(run(&reader, "giraffe").is_empty());
        assert_eq!(
            run(&reader, "zebra")
                .iter()
                .filter(|h| h.id.starts_with("message:"))
                .count(),
            1
        );
        assert_eq!(loads() - before, 3);
    }

    #[test]
    fn deleted_and_archived_sessions_drop_out() {
        let (dir, store) = file_store();
        fixture(&store);
        let reader = store.search_reader().unwrap().unwrap();
        assert!(!run(&reader, "giraffe").is_empty());
        store
            .conn
            .execute("DELETE FROM sessions WHERE id='a'", [])
            .unwrap();
        let reader = store.search_reader().unwrap().unwrap();
        assert!(run(&reader, "giraffe").is_empty());
        assert_eq!(indexed_rows(&dir), 1);
    }

    #[test]
    fn a_search_cancelled_mid_build_returns_nothing_and_keeps_its_progress() {
        let (dir, store) = file_store();
        fixture(&store);
        put(
            &store,
            "c",
            "Gamma",
            json!([{"id":"1","role":"user","text":"zebra again"}]),
            100,
        );
        let reader = store.search_reader().unwrap().unwrap();
        let flag = Arc::new(AtomicBool::new(false));
        let before = loads();
        super::super::index_search::CANCEL_AFTER
            .with(|hook| *hook.borrow_mut() = Some((2, flag.clone())));
        let (hits, truncated) = reader.search_sessions("zebra", flag).unwrap();
        super::super::index_search::CANCEL_AFTER.with(|hook| *hook.borrow_mut() = None);
        assert!(hits.is_empty() && !truncated);
        assert_eq!(loads() - before, 2);
        assert!(indexed_rows(&dir) >= 1);
        // The next search only decodes what the cancelled one did not reach.
        assert_eq!(run(&reader, "zebra").len(), 5);
        assert!(loads() - before <= 3);
        let early = Arc::new(AtomicBool::new(true));
        assert!(reader.search_sessions("zebra", early).unwrap().0.is_empty());
    }

    #[test]
    fn dotted_capital_i_matches_like_the_literal_check() {
        let (_dir, indexed) = file_store();
        let direct = Store::open_monocode(Path::new(":memory:")).unwrap();
        for store in [&indexed, &direct] {
            put(
                store,
                "t",
                "Turkish",
                json!([{"id":"1","role":"user","text":"the TABİ answer"}]),
                200,
            );
        }
        let reader = indexed.search_reader().unwrap().unwrap();
        for query in ["abi", "tabi", "TABİ", "İ ans", "the tab"] {
            assert_eq!(
                summary(&reader, query),
                summary(&direct, query),
                "query {query:?}"
            );
        }
        assert_eq!(run(&reader, "abi").len(), 1);
    }

    #[test]
    fn mono_blocks_changes_are_detected_without_a_timestamp_change() {
        let (_dir, store) = file_store();
        let schema = LEGACY_MONO_TRANSCRIPTS_SCHEMA;
        store
            .conn
            .execute_batch(&format!(
                "CREATE TABLE IF NOT EXISTS mono_transcripts ({schema}"
            ))
            .unwrap();
        let id = store.create("codex", "/project").unwrap().id;
        let original = store.persisted_session_id(id).unwrap();
        store
            .conn
            .execute("INSERT INTO mono_transcripts VALUES(?1)", [&original])
            .unwrap();
        let mut blocks = vec![json!({"id":"a","role":"user","text":"first walrus"})];
        store.shared_store_blocks(id, &blocks).unwrap();
        let reader = store.search_reader().unwrap().unwrap();
        assert_eq!(run(&reader, "walrus").len(), 1);
        assert!(run(&reader, "narwhal").is_empty());
        let updated: i64 = store
            .conn
            .query_row(
                "SELECT updated_at FROM sessions WHERE id=?1",
                [&original],
                |r| r.get(0),
            )
            .unwrap();
        blocks.push(json!({"id":"b","role":"assistant","text":"then a narwhal"}));
        store.shared_store_blocks(id, &blocks).unwrap();
        store
            .conn
            .execute(
                "UPDATE sessions SET updated_at=?2 WHERE id=?1",
                params![original, updated],
            )
            .unwrap();
        let reader = store.search_reader().unwrap().unwrap();
        assert_eq!(run(&reader, "narwhal").len(), 1);
    }

    #[test]
    fn searching_never_modifies_the_desktop_database() {
        let (dir, store) = file_store();
        fixture(&store);
        store
            .conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        let path = dir.path().join("monocode.db");
        let before = std::fs::read(&path).unwrap();
        let reader = store.search_reader().unwrap().unwrap();
        assert!(!run(&reader, "zebra").is_empty());
        assert!(!run(&reader, "ze").is_empty());
        drop(reader);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let tables: i64 = store
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name LIKE 'rows%' OR name='docs'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0);
    }

    #[test]
    fn archived_and_empty_sessions_are_not_kept_in_the_index() {
        let (dir, store) = file_store();
        fixture(&store);
        put(&store, "e", "Empty", json!([]), 50);
        store
            .conn
            .execute("UPDATE sessions SET has_user_message=0 WHERE id='e'", [])
            .unwrap();
        let reader = store.search_reader().unwrap().unwrap();
        assert!(!run(&reader, "zebra").is_empty());
        let docs: i64 = Connection::open(dir.path().join("monocode.db.search.sqlite3"))
            .unwrap()
            .query_row("SELECT count(*) FROM docs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(docs, 2);
    }

    #[test]
    fn an_unknown_cache_version_is_rebuilt_and_an_unusable_cache_falls_back() {
        let (dir, store) = file_store();
        fixture(&store);
        let reader = store.search_reader().unwrap().unwrap();
        assert!(!run(&reader, "giraffe").is_empty());
        let cache = dir.path().join("monocode.db.search.sqlite3");
        Connection::open(&cache)
            .unwrap()
            .execute_batch("PRAGMA user_version=99;")
            .unwrap();
        let before = loads();
        assert!(!run(&reader, "giraffe").is_empty());
        assert_eq!(loads() - before, 2);
        // A cache file that is not a database must not break search.
        drop(reader);
        std::fs::remove_file(dir.path().join("monocode.db.search.sqlite3-wal")).ok();
        std::fs::remove_file(dir.path().join("monocode.db.search.sqlite3-shm")).ok();
        std::fs::write(&cache, b"not a database at all, just text").unwrap();
        let reader = store.search_reader().unwrap().unwrap();
        assert!(!run(&reader, "giraffe").is_empty());
        // The damaged file was replaced by a working cache, not just bypassed.
        let before = loads();
        assert!(!run(&reader, "giraffe").is_empty());
        assert_eq!(loads(), before);
        assert_eq!(indexed_rows(&dir), 4);
    }

    #[test]
    fn in_memory_stores_search_without_an_index() {
        let store = Store::open_monocode(Path::new(":memory:")).unwrap();
        fixture(&store);
        assert!(!run(&store, "zebra").is_empty());
    }
}

#[test]
fn a_monos_older_pages_feed_the_mentioned_file_evidence() {
    use crate::mobile::mentioned_file::Evidence;
    let mut blocks = vec![
        json!({"id":"q","role":"user","text":"Make a report","sentAt":1_700_000_001_000u64}),
        json!({"id":"run","role":"tool","text":"Run","tool":{"callId":"c","kind":"execute","title":"Run","status":"completed",
               "rawInput":{"command":"python gen.py > casium/reports/old.html"},"detail":"wrote casium/reports/other.html"}}),
        json!({"id":"a","role":"assistant","text":"| Report | File |\n|---|---|\n| Old | [old](casium/reports/old.html) |\n| Other | `casium/reports/other.html` |"}),
    ];
    blocks.extend((0..25).flat_map(|turn| {
        [
            json!({"id":format!("p{turn}"),"role":"user","text":format!("Question {turn}"),"sentAt":1_700_000_002_000u64 + turn}),
            json!({"id":format!("r{turn}"),"role":"assistant","text":format!("Answer {turn}")}),
        ]
    }));
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _) = indexed_blocks(&mut store, &blocks);
    // The newest window holds neither the table nor the command.
    let mut evidence = Evidence::from_rows(&store.load(id).unwrap().rows);
    assert!(evidence.assistant.is_empty() && evidence.loose.is_empty());
    let mut cursor = store.history_before(id).unwrap();
    while let Some(before) = cursor {
        let page = store.load_before(id, before, false).unwrap();
        evidence.absorb_rows(&page.rows);
        cursor = page.before.filter(|next| *next != before);
    }
    assert_eq!(
        evidence.assistant,
        ["casium/reports/old.html", "casium/reports/other.html"]
    );
    for token in ["casium/reports/old.html", "casium/reports/other.html"] {
        assert!(evidence.loose.iter().any(|t| t == token), "{token}");
    }
    // The conversation began at its first prompt.
    assert_eq!(evidence.started_ms, Some(1_700_000_001_000));
}

#[test]
fn a_shared_session_records_when_it_was_created() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let before = crate::time::now_ms();
    let id = store.create("codex", "/project").unwrap().id;
    let created = store.session_created_at(id).unwrap().unwrap();
    assert!(created >= before && created <= crate::time::now_ms());
    // A remote session (negative id) has none here.
    assert_eq!(store.session_created_at(-1).unwrap(), None);
}

/// A history with every kind of block the open path reads metadata from: a
/// hidden block, rich prompts with receipts, a steer, an operator prompt, an
/// internal prompt, an interjection, tools, a Mono card and a draft in the
/// middle, with long multi-row Unicode text.
fn open_corpus() -> Vec<Value> {
    let long = "🙂 café 漢字 \"quoted\" back\\slash\n".repeat(400);
    vec![
        json!({"id":"hidden","role":"system","text":"","future":true}),
        json!({"id":"first","role":"user","text":"Saved prompt","sentAt":90,"startedAt":100,
               "durationMs":9500,"providerTurnId":"provider-turn",
               "turnModel":{"harness":"claude","id":"claude:old-model","name":"Saved Model","future":true},
               "turnMetrics":{"inputTokens":100,"outputTokens":20,"cacheReadTokens":40,"cacheHitPercent":40.5},
               "noteCard":{"id":"note-one","title":"Saved context"},
               "attachments":[{"id":"a","path":"/image.png","mimeType":"image/png","kind":"image","size":50}]}),
        json!({"id":"reasoning","role":"reasoning","text":"Thinking about it"}),
        json!({"id":"tool","role":"tool","text":"Read file","tool":{"callId":"call","kind":"read","title":"Read file",
               "status":"completed","detail":long,"preview":{"path":"/source.rs"}}}),
        json!({"id":"answer","role":"assistant","text":long}),
        json!({"id":"note","role":"system","text":"Heads up","interjection":{"customType":"hint","severity":"info"}}),
        json!({"id":"steer","role":"user","text":"Also do this","sentAt":150}),
        json!({"id":"operator","role":"user","text":"/mono Run the plan","sentAt":200,"startedAt":210,"durationMs":50,
               "turnModel":{"harness":"codex","id":"codex:model","name":"Model"}}),
        json!({"id":"draft","role":"user","text":"Unsent draft","draft":true,"futureDraft":"keep"}),
        json!({"id":"card","role":"assistant","text":"","monoCard":{"id":"card-one","title":"Card"}}),
        json!({"id":"completion","role":"user","text":"Completion","internal":true,"startedAt":20000,"durationMs":0,
               "turnModel":{"harness":"codex","id":"codex:actual-model","name":"Actual Model"}}),
        json!({"id":"reply","role":"assistant","text":"Done"}),
        json!({"id":"error","role":"system","text":"It failed","notice":"error"}),
        json!({"id":"legacy","role":"user","text":"Unknown old model"}),
        json!({"id":"legacy-answer","role":"assistant","text":"Old answer"}),
    ]
}

/// Everything a chat reads when it opens, in a form that compares.
type Opened = (Vec<Row>, Value, Value, Option<HistoryRevision>);

fn revision(store: &Store, id: i64) -> Option<HistoryRevision> {
    store
        .shared
        .as_ref()
        .unwrap()
        .snapshots
        .borrow()
        .get(&id)
        .copied()
}
/// The three readers a chat used to call on open, in that order.
fn read_separately(store: &Store, id: i64) -> Opened {
    let settings = store.agent_settings(id).unwrap();
    let rows = store.load(id).unwrap().rows;
    let follow_ups = store.follow_ups(id).unwrap();
    (
        rows,
        serde_json::to_value(settings).unwrap(),
        serde_json::to_value(follow_ups).unwrap(),
        revision(store, id),
    )
}
fn read_for_open(store: &Store, id: i64) -> Opened {
    let opened = store.load_for_open(id, true);
    (
        opened.transcript.unwrap().rows,
        serde_json::to_value(opened.settings.unwrap()).unwrap(),
        serde_json::to_value(opened.follow_ups.unwrap().unwrap()).unwrap(),
        revision(store, id),
    )
}
fn blob(store: &Store, original: &str) -> String {
    store
        .conn
        .query_row(
            "SELECT blocks_json FROM sessions WHERE id=?1",
            [original],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn opening_a_blob_history_matches_the_separate_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let blocks = open_corpus();
    let (id, original) = {
        let store = Store::open_monocode(&path).unwrap();
        let (id, original) = saved(&store, json!(blocks));
        let queued = json!([
            {"id":"queued","text":"Next","attachments":[{"id":"image","path":"/image.png"}]},
            {"id":"delivered","text":"Already sent"}
        ]);
        store
            .conn
            .execute(
                "UPDATE sessions SET queued_messages_json=?2,is_draft=1 WHERE id=?1",
                params![original, queued.to_string()],
            )
            .unwrap();
        store
            .save_setting(&format!("mono-delivered:{id}:delivered"), "1")
            .unwrap();
        (id, original)
    };
    // Two fresh stores, as two launches would see the file.
    let separate = Store::open_monocode(&path).unwrap();
    let combined = Store::open_monocode(&path).unwrap();
    let before = blob(&combined, &original);
    let expected = read_separately(&separate, id);
    let opened = read_for_open(&combined, id);
    assert_eq!(opened.0, expected.0, "rows");
    assert_eq!(opened.1, expected.1, "settings");
    assert_eq!(opened.2, expected.2, "follow-ups");
    assert_eq!(opened.3, expected.3, "revision");
    assert_eq!(
        opened.3,
        Some(HistoryRevision::of(&combined.shared_blocks(id).unwrap()))
    );
    // The corpus really exercises what the open path computes.
    let settings: Value = opened.1.clone();
    assert!(settings["operator_enabled"] == true || settings["operatorEnabled"] == true);
    assert!(settings["turns"].as_object().unwrap().len() >= 4);
    let queue = opened.2.clone();
    assert_eq!(queue["messages"].as_array().unwrap().len(), 1);
    assert_eq!(queue["draft"]["text"], "Unsent draft");
    assert!(queue["draft"]["at"].as_u64().unwrap() > 3);
    assert_eq!(
        blob(&combined, &original),
        before,
        "blocks_json is untouched"
    );
    assert_eq!(blob(&separate, &original), before);
    // Without the queue, the other two parts are the same.
    let without = combined.load_for_open(id, false);
    assert!(without.follow_ups.is_none());
    assert_eq!(without.transcript.unwrap().rows, expected.0);
    assert_eq!(
        serde_json::to_value(without.settings.unwrap()).unwrap(),
        expected.1
    );
}

#[test]
fn opening_an_original_desktop_schema_blob_matches_the_separate_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let blocks = open_corpus();
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(LEGACY_SESSION_STORE_MIGRATION_V1)
            .unwrap();
        conn.execute(
            "INSERT INTO sessions VALUES('old-string-id','/project','codex','codex:old','{}','supervised','Old title','thread',?1,1,2)",
            [json!(blocks).to_string()],
        )
        .unwrap();
    }
    let original = std::fs::read(&path).unwrap();
    let separate = Store::open_monocode(&path).unwrap();
    let combined = Store::open_monocode(&path).unwrap();
    let id = separate.sessions().unwrap().pop().unwrap().id;
    assert_eq!(combined.sessions().unwrap().pop().unwrap().id, id);
    let expected = read_separately(&separate, id);
    let opened = read_for_open(&combined, id);
    assert_eq!(opened.0, expected.0, "rows");
    assert_eq!(opened.1, expected.1, "settings");
    assert_eq!(opened.2, expected.2, "follow-ups");
    assert_eq!(opened.3, expected.3, "revision");
    assert!(opened.3.is_some());
    drop((separate, combined));
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "no migration or write"
    );
}

#[test]
fn opening_an_indexed_mono_keeps_its_window_reader() {
    let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _, blocks) = indexed_mono(&mut store, 30);
    let opened = read_for_open(&store, id);
    // A new launch: no window or revision chosen yet.
    store.shared.as_ref().unwrap().windows.borrow_mut().clear();
    store
        .shared
        .as_ref()
        .unwrap()
        .snapshots
        .borrow_mut()
        .clear();
    let expected = read_separately(&store, id);
    assert_eq!(opened.0, expected.0, "rows");
    assert_eq!(opened.1, expected.1, "settings");
    assert_eq!(opened.2, expected.2, "follow-ups");
    assert_eq!(opened.3, expected.3, "revision");
    assert!(
        opened.0.len() < blocks.len(),
        "only the newest turns are read, {} of {} rows",
        opened.0.len(),
        blocks.len()
    );
}

#[test]
fn opening_reads_the_blob_history_once() {
    use rusqlite::hooks::{AuthAction, Authorization};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _) = saved(&store, json!(open_corpus()));
    let reads = Arc::new(AtomicUsize::new(0));
    let counter = reads.clone();
    store
        .conn
        .authorizer(Some(move |context: rusqlite::hooks::AuthContext<'_>| {
            if matches!(
                context.action,
                AuthAction::Read {
                    table_name: "sessions",
                    column_name: "blocks_json"
                }
            ) {
                counter.fetch_add(1, Ordering::SeqCst);
            }
            Authorization::Allow
        }))
        .unwrap();
    let _ = read_separately(&store, id);
    assert!(
        reads.swap(0, Ordering::SeqCst) >= 3,
        "the counter sees the separate readers' reads"
    );
    store
        .shared
        .as_ref()
        .unwrap()
        .snapshots
        .borrow_mut()
        .clear();
    let _ = read_for_open(&store, id);
    assert_eq!(reads.load(Ordering::SeqCst), 1);
}

#[test]
fn opening_keeps_the_write_revision_guard() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let mut store = Store::open_monocode(&path).unwrap();
    let (id, original) = saved(&store, json!(open_corpus()));
    let mut transcript = store.load_for_open(id, true).transcript.unwrap();
    let from = transcript.begin("user");
    transcript.append("Continue the same conversation");
    store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap();
    assert_eq!(
        store.shared_blocks(id).unwrap().last().unwrap()["text"],
        "Continue the same conversation"
    );
    // Another window edits the history; the next write must refuse.
    Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE sessions SET blocks_json=json_set(blocks_json,'$[0].future','edited') WHERE id=?1",
            [&original],
        )
        .unwrap();
    let from = transcript.begin("user");
    transcript.append("Another message");
    let error = store
        .write_rows(id, from, &transcript.rows[from..])
        .unwrap_err();
    assert!(error.contains("changed in another window"), "{error}");
}

#[test]
fn an_unreadable_blob_history_fails_without_recording_a_revision() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, original) = saved(&store, json!([]));
    store
        .conn
        .execute(
            "UPDATE sessions SET blocks_json='[{\"id\":' WHERE id=?1",
            [&original],
        )
        .unwrap();
    let opened = store.load_for_open(id, true);
    assert!(opened.transcript.is_err());
    assert_eq!(
        opened.transcript.unwrap_err(),
        store.load(id).unwrap_err(),
        "the same error as the separate reader"
    );
    assert!(opened.follow_ups.unwrap().is_err());
    assert_eq!(revision(&store, id), None);
}

/// A timing breakdown of opening a long blob chat, for choosing what to
/// optimise. Run it on a release build against a database that holds one:
///
///   MONOCODE_PERF_DB=/path/zptah.db cargo test --profile release \
///     --manifest-path crates/monocode-gpui/Cargo.toml -p monocode-core \
///     perf_blob_open_phases -- --ignored --nocapture
///
/// The longest chat in the database is read; nothing is written.
#[test]
#[ignore = "a benchmark: set MONOCODE_PERF_DB to a database with a long chat"]
fn perf_blob_open_phases() {
    use std::time::{Duration, Instant};
    let Some(path) = std::env::var_os("MONOCODE_PERF_DB") else {
        eprintln!("MONOCODE_PERF_DB is not set");
        return;
    };
    let store = Store::read_monocode(Path::new(&path)).unwrap();
    let id = store
        .sessions()
        .unwrap()
        .into_iter()
        .max_by_key(|session| {
            let original = store.persisted_session_id(session.id).unwrap();
            blob(&store, &original).len()
        })
        .unwrap()
        .id;
    let original = store.persisted_session_id(id).unwrap();
    let raw = blob(&store, &original);
    eprintln!("chat {id}: {:.1} MiB", raw.len() as f64 / 1048576.);
    const RUNS: usize = 11;
    fn report(name: &str, mut times: Vec<Duration>) {
        times.sort();
        let ms = |d: Duration| d.as_secs_f64() * 1000.;
        eprintln!(
            "{name:<42} min {:>7.1}  p50 {:>7.1}  p95 {:>7.1} ms",
            ms(times[0]),
            ms(times[times.len() / 2]),
            ms(times[(times.len() * 95).div_ceil(100) - 1]),
        );
    }
    fn timed<R>(mut step: impl FnMut() -> R) -> Vec<Duration> {
        (0..RUNS)
            .map(|_| {
                let started = Instant::now();
                std::hint::black_box(step());
                started.elapsed()
            })
            .collect()
    }
    report(
        "blob read (SELECT blocks_json)",
        timed(|| blob(&store, &original)),
    );
    report(
        "parse to Vec<Value>",
        timed(|| parse::<Vec<Value>>(&raw).unwrap()),
    );
    report(
        "raw split to Vec<&RawValue>",
        timed(|| serde_json::from_str::<Vec<&serde_json::value::RawValue>>(&raw).unwrap()),
    );
    let blocks: Vec<Value> = parse(&raw).unwrap();
    let raws: Vec<&serde_json::value::RawValue> = serde_json::from_str(&raw).unwrap();
    report(
        "parse every raw element to Value",
        timed(|| {
            raws.iter()
                .map(|raw| serde_json::from_str::<Value>(raw.get()).unwrap())
                .collect::<Vec<_>>()
        }),
    );
    report(
        "blocks::project, all blocks",
        timed(|| blocks::project(&blocks).unwrap()),
    );
    report("project_turns", timed(|| project_turns(&blocks).unwrap()));
    report(
        "HistoryRevision::of",
        timed(|| HistoryRevision::of(&blocks)),
    );
    let tail = blocks.len().saturating_sub(blocks.len() / 40 * 10);
    report(
        "tail only: raw split + parse + project",
        timed(|| {
            let raws: Vec<&serde_json::value::RawValue> = serde_json::from_str(&raw).unwrap();
            let tail: Vec<Value> = raws[tail..]
                .iter()
                .map(|raw| serde_json::from_str(raw.get()).unwrap())
                .collect();
            blocks::project(&tail).unwrap()
        }),
    );
    report(
        "drop of the parsed Values",
        (0..RUNS)
            .map(|_| {
                let values: Vec<Value> = parse(&raw).unwrap();
                let started = Instant::now();
                drop(std::hint::black_box(values));
                started.elapsed()
            })
            .collect(),
    );
    report("follow_ups", timed(|| store.follow_ups(id).unwrap()));
    report(
        "today: agent_settings + load + follow_ups",
        timed(|| {
            (
                store.agent_settings(id).unwrap(),
                store.load(id).unwrap(),
                store.follow_ups(id).unwrap(),
            )
        }),
    );
    report(
        "load_for_open(follow_ups)",
        timed(|| store.load_for_open(id, true)),
    );
}

/// `turns` prompts, each with a tool block and a reply, after a hidden
/// preamble block, with floats that must survive a per-block parse.
fn long_blob(turns: usize) -> Vec<Value> {
    let mut blocks = vec![json!({"id":"preamble","role":"system","text":"","future":-0.0})];
    for turn in 0..turns {
        blocks.push(
            json!({"id":format!("u{turn}"),"role":"user","text":format!("Question {turn}"),
            "sentAt":1000 + turn,"startedAt":1000 + turn,"durationMs":5,
            "turnModel":{"harness":"claude","id":"claude:m","name":"M"},
            "turnMetrics":{"cacheHitPercent":95.12525746447635 + turn as f64,"inputTokens":turn}}),
        );
        blocks.push(json!({"id":format!("t{turn}"),"role":"tool","text":"Run","tool":{"callId":format!("c{turn}"),
            "kind":"execute","title":"Run","status":"completed","detail":format!("output {turn}\n").repeat(30),
            "future":[0.1, -0.0, 1e300, 5e-324]}}));
        blocks.push(
            json!({"id":format!("a{turn}"),"role":"assistant","text":format!("Answer {turn}")}),
        );
    }
    blocks
}
fn previewed(
    store: &Store,
    id: i64,
    rows_after: Option<usize>,
) -> (Option<Vec<Row>>, Option<HistoryRevision>, Opened) {
    let mut sent = None;
    let mut revision_at_send = Some(None);
    let opened = store.load_for_open_previewing(
        id,
        true,
        Some(super::super::PreviewRequest {
            min_bytes: 0,
            rows_after,
            send: &mut |rows| {
                revision_at_send = Some(revision(store, id));
                sent = Some(rows);
            },
        }),
    );
    (
        sent,
        revision_at_send.flatten(),
        (
            opened.transcript.unwrap().rows,
            serde_json::to_value(opened.settings.unwrap()).unwrap(),
            serde_json::to_value(opened.follow_ups.unwrap().unwrap()).unwrap(),
            revision(store, id),
        ),
    )
}
/// The index of the `n`th prompt row before `before`, as the window picks it.
fn nth_prompt_before(rows: &[Row], before: usize, n: usize) -> Option<usize> {
    rows[..before.min(rows.len())]
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, row)| row.first && row.is_prompt())
        .nth(n - 1)
        .map(|(at, _)| at)
}

#[test]
fn a_preview_is_a_suffix_of_the_full_projection_and_only_for_long_histories() {
    use crate::store::PAGE_TURNS;
    for turns in [1, 2, PAGE_TURNS - 1] {
        let store = Store::open_monocode(Path::new(":memory:")).unwrap();
        let (id, _) = saved(&store, json!(long_blob(turns)));
        let (sent, _, _) = previewed(&store, id, None);
        assert!(sent.is_none(), "{turns} turns are shown whole");
    }
    // Only a hidden preamble and no prompt at all.
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _) = saved(
        &store,
        json!(vec![json!({"id":"p","role":"system","text":""}); 50]),
    );
    assert!(previewed(&store, id, None).0.is_none());
    for turns in [PAGE_TURNS, PAGE_TURNS + 1, 60] {
        let store = Store::open_monocode(Path::new(":memory:")).unwrap();
        let (id, _) = saved(&store, json!(long_blob(turns)));
        let (sent, _, opened) = previewed(&store, id, None);
        let full = &opened.0;
        // Hidden preamble blocks above the first prompt make no rows, so with
        // exactly PAGE_TURNS prompts the preview may be everything.
        let rows = sent.expect("a history of PAGE_TURNS prompts or more");
        assert!(!rows.is_empty());
        assert!(rows.len() < full.len() || turns == PAGE_TURNS);
        assert_eq!(rows, full[full.len() - rows.len()..]);
        let start = nth_prompt_before(full, full.len(), PAGE_TURNS).unwrap();
        assert!(full.len() - rows.len() <= start, "it covers the window");
    }
}

#[test]
fn a_preview_around_a_saved_position_counts_rows_from_the_end() {
    use crate::store::PAGE_TURNS;
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _) = saved(&store, json!(long_blob(80)));
    let full = previewed(&store, id, None).2 .0;
    for anchor in [full.len() - 1, full.len() - 30, full.len() - 60] {
        let after = full.len() - 1 - anchor;
        let (sent, _, opened) = previewed(&store, id, Some(after));
        assert_eq!(opened.0, full);
        let rows = sent.expect("a long history");
        let first = full.len() - rows.len();
        assert_eq!(rows, full[first..]);
        assert!(first <= anchor, "the saved row is inside the preview");
        // Its window is the one the full history would open on.
        let window = nth_prompt_before(&full, anchor + 1, PAGE_TURNS).unwrap();
        assert!(first <= window);
    }
    // A saved row far from the end would make the preview most of the history
    // (parsed twice): nothing is previewed, and the full open is the same.
    for anchor in [full.len() / 2, 40] {
        let (sent, at_send, opened) = previewed(&store, id, Some(full.len() - 1 - anchor));
        assert!(sent.is_none() && at_send.is_none());
        assert_eq!(opened.0, full);
    }
    // A saved row further back than the history reaches is not previewed.
    assert!(previewed(&store, id, Some(full.len() + 5)).0.is_none());
}

#[test]
fn a_tool_heavy_tail_is_previewed_however_many_bytes_it_holds() {
    use crate::store::PAGE_TURNS;
    let mut blocks = Vec::new();
    for turn in 0..PAGE_TURNS + 4 {
        blocks
            .push(json!({"id":format!("u{turn}"),"role":"user","text":format!("Question {turn}")}));
        for tool in 0..8 {
            blocks.push(json!({"id":format!("t{turn}-{tool}"),"role":"tool","text":"Run","tool":{
                "callId":format!("c{turn}-{tool}"),"kind":"execute","title":"Run","status":"completed",
                "detail":format!("line {turn}-{tool}\n").repeat(12_000)}}));
        }
        blocks.push(json!({"id":format!("a{turn}"),"role":"assistant","text":"Done"}));
    }
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (id, _) = saved(&store, json!(blocks));
    let (sent, at_send, opened) = previewed(&store, id, None);
    let rows = sent.expect("the newest turns are previewed");
    let bytes: usize = rows.iter().map(|row| row.text.len()).sum();
    assert!(
        bytes > 4 * 1024 * 1024,
        "the tail holds {bytes} bytes of text"
    );
    assert_eq!(at_send, None);
    assert_eq!(rows, opened.0[opened.0.len() - rows.len()..]);
    // The same open without a preview gives the same revision and rows.
    let plain = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (other, _) = saved(&plain, json!(blocks));
    let expected = read_for_open(&plain, other);
    assert_eq!(opened.0, expected.0);
    assert_eq!(opened.3, expected.3);
}

#[test]
fn a_preview_records_no_revision_and_the_full_open_is_unchanged() {
    let store = Store::open_monocode(Path::new(":memory:")).unwrap();
    let mut blocks = long_blob(40);
    // The reused tail blocks include an operator prompt and a draft.
    blocks.push(json!({"id":"operator","role":"user","text":"/mono Run the plan","sentAt":9000,
        "startedAt":9001,"durationMs":5,"turnModel":{"harness":"codex","id":"codex:model","name":"Model"}}));
    blocks.push(json!({"id":"draft","role":"user","text":"Unsent draft","draft":true}));
    let (id, _) = saved(&store, json!(blocks));
    let (sent, at_send, opened) = previewed(&store, id, None);
    assert!(sent.is_some());
    assert!(opened.1["operator_enabled"] == true || opened.1["operatorEnabled"] == true);
    assert_eq!(opened.2["draft"]["text"], "Unsent draft");
    assert!(opened.2["draft"]["at"].as_u64().unwrap() > 0);
    assert_eq!(
        at_send, None,
        "nothing is recorded when the preview is sent"
    );
    // Per-block parsing gives the same blocks, so the same revision and rows.
    assert_eq!(
        opened.3,
        Some(HistoryRevision::of(&store.shared_blocks(id).unwrap()))
    );
    let plain = Store::open_monocode(Path::new(":memory:")).unwrap();
    let (other, _) = saved(&plain, json!(blocks));
    let expected = read_for_open(&plain, other);
    assert_eq!(opened.0, expected.0, "rows");
    assert_eq!(opened.1, expected.1, "settings");
    assert_eq!(opened.2, expected.2, "follow-ups");
    assert_eq!(opened.3, expected.3, "revision");
}

#[test]
fn parsing_each_block_of_a_split_history_equals_parsing_the_whole_array() {
    let blocks = long_blob(30);
    let raw = json!(blocks).to_string();
    let whole: Vec<Value> = parse(&raw).unwrap();
    let split: Vec<&serde_json::value::RawValue> = serde_json::from_str(&raw).unwrap();
    let each: Vec<Value> = split
        .iter()
        .map(|block| parse(block.get()).unwrap())
        .collect();
    assert_eq!(whole, each);
    assert_eq!(HistoryRevision::of(&whole), HistoryRevision::of(&each));
    // Floats are what a revision tells apart: negative zero, exponents, ULPs.
    let floats =
        r#"[{"a":-0.0,"b":0.1,"c":1e300,"d":5e-324,"e":95.12525746447635,"f":-0,"g":1.0}]"#;
    let whole: Vec<Value> = parse(floats).unwrap();
    let split: Vec<&serde_json::value::RawValue> = serde_json::from_str(floats).unwrap();
    let each: Vec<Value> = split
        .iter()
        .map(|block| parse(block.get()).unwrap())
        .collect();
    assert_eq!(whole, each);
    assert_eq!(HistoryRevision::of(&whole), HistoryRevision::of(&each));
    assert_eq!(whole[0]["e"].to_string(), each[0]["e"].to_string());
}

#[test]
fn shared_folders_migrate_from_native_rows_and_desktop_preferences_without_losing_any() {
    use crate::session_groups::{Folder, Groups};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("monocode.db");
    let (a, b, c) = {
        let store = Store::open_monocode(&path).unwrap();
        (
            store.create("codex", "/work/a").unwrap(),
            store.create("codex", "/work/b").unwrap(),
            store.create("codex", "/work/c").unwrap(),
        )
    };
    let store = Store::open_monocode(&path).unwrap();
    let wires: Vec<String> = [a.id, b.id, c.id]
        .iter()
        .map(|id| store.persisted_session_id(*id).unwrap())
        .collect();
    // Project a has a native shared row; the desktop also has folders for it (the native row wins).
    let native = Groups {
        folders: vec![Folder {
            id: "na".into(),
            name: "Docs".into(),
            session_ids: vec![a.id],
            collapsed: true,
            color_index: Some(2),
            custom_color: None,
        }],
        ..Default::default()
    };
    store
        .shared_save_setting("groups:/work/a", &encode(&native).unwrap())
        .unwrap();
    drop(store);
    let preferences = std::sync::Arc::new(
        crate::desktop_preferences::DesktopPreferences::from_values(&[(
            "monocode.sessionFolders",
            json!({
                "/work/a": [{"id": "da", "name": "Desktop A", "sessionIds": [wires[0]]}],
                "/work/b": [{"id": "db", "name": "docs", "sessionIds": [wires[1]]}],
                "/work/c": [
                    {"id": "dc", "name": "Gone", "sessionIds": ["not-a-session"]},
                    {"id": "dd", "name": "Kept", "sessionIds": [wires[2], "not-a-session"]}
                ],
            }),
        )]),
    );
    let store = Store::open_monocode_with_preferences_for_test(&path, preferences.clone()).unwrap();
    let projects = vec!["/work/a".to_string(), "/work/b".to_string()];
    let groups = store.groups(&projects).unwrap();
    let mut members: Vec<i64> = groups
        .folders
        .iter()
        .flat_map(|f| f.session_ids.clone())
        .collect();
    members.sort();
    let mut expected = [a.id, b.id, c.id];
    expected.sort();
    assert_eq!(members, expected, "every resolvable assignment is kept");
    let names: Vec<_> = groups.folders.iter().map(|f| f.name.as_str()).collect();
    assert!(
        names.contains(&"Docs (a)") && names.contains(&"docs (b)"),
        "{names:?}"
    );
    assert!(names.contains(&"Kept"));
    assert!(
        !names.contains(&"Desktop A"),
        "a project with a native row ignores its desktop folders"
    );
    assert!(
        groups.folder("na").unwrap().collapsed,
        "native state is kept"
    );
    // Saved once: the global key now wins and a second run (any project order) changes nothing.
    assert!(store.shared_setting("folders:global").unwrap().is_some());
    assert_eq!(store.groups(&[]).unwrap(), groups);
    drop(store);
    let store = Store::open_monocode_with_preferences_for_test(&path, preferences).unwrap();
    assert_eq!(store.groups(&projects).unwrap(), groups);
    assert!(
        store
            .shared_settings_with_key_prefix("groups:")
            .unwrap()
            .iter()
            .any(|(p, _)| p == "/work/a"),
        "the old shared rows stay"
    );
}
