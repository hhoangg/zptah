//! Threads whose provider session is gone (spec 6.2). The runtime does not branch on a Mono's
//! chat type: a Single Mono's permanent thread and a Threads Mono's thread both run through
//! `run_turn_using`, so the turn tests build the Mono of each type and run the same turn.
use super::*;
use monocode_core::mono::{ChatType, Mono, compaction, provider_files};
use std::{os::unix::fs::PermissionsExt, path::PathBuf};

const OLD: &str = "11111111-1111-4111-8111-111111111111";

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "monocode-runtime-continue-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn row(role: &str, text: &str) -> Row {
    Row {
        role: role.into(),
        text: text.into(),
        first: true,
        sent_at: None,
    }
}

/// A session of `harness` that already holds one exchange and the provider session `OLD`.
fn session_with_history(store: &mut Store, cwd: &str, harness: &str) -> Session {
    let mut summary = store.create(harness, cwd).unwrap();
    store
        .write_rows(
            summary.id,
            0,
            &[
                row("user", "Plan the release"),
                row("assistant", "Start with the notes."),
            ],
        )
        .unwrap();
    store.provider_id(summary.id, OLD).unwrap();
    summary.provider_id = Some(OLD.into());
    summary
}

#[test]
fn the_gone_session_is_retired_and_the_summary_marks_the_point() {
    let fixture = Fixture::new("summary");
    let mut store = Store::open_monocode(&fixture.0.join("sessions.db")).unwrap();
    let summary = session_with_history(&mut store, fixture.0.to_str().unwrap(), "claude");
    let store: Database = Arc::new(Mutex::new(store));
    let mut transcript = locked(&store).unwrap().load(summary.id).unwrap();
    let at = continue_in_new_context(
        &store,
        &summary,
        &mut transcript,
        2,
        OLD,
        &AtomicBool::new(false),
        |rows| {
            assert_eq!(rows.len(), 2, "the summary reads the saved transcript");
            ("Release plan: notes first.".into(), true)
        },
    )
    .unwrap();
    assert_eq!(at, 2);
    let saved = locked(&store).unwrap().load(summary.id).unwrap();
    assert_eq!(saved.rows.len(), 3, "");
    let marker = compaction::last_marker(&saved.rows).expect("the point is marked");
    assert_eq!(marker.summary, "Release plan: notes first.");
    assert_eq!(marker.upto, 3);
    // The provider session is retired and the fresh one is told the summary.
    let db = locked(&store).unwrap();
    assert_eq!(
        db.mono_session(summary.id).unwrap().unwrap().provider_id,
        None
    );
    assert_eq!(
        provider_files::retired_sessions(&db, summary.id)
            .unwrap()
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>(),
        vec![OLD]
    );
    let mut with_message = saved.rows.clone();
    with_message.push(row("user", "What next?"));
    let brief = compaction::brief(&with_message[..3]);
    assert!(brief.contains("Release plan: notes first."), "{brief}");
}

#[test]
fn a_stop_during_the_summary_writes_no_card_and_keeps_the_session() {
    let fixture = Fixture::new("stopped");
    let mut store = Store::open_monocode(&fixture.0.join("sessions.db")).unwrap();
    let summary = session_with_history(&mut store, fixture.0.to_str().unwrap(), "claude");
    let store: Database = Arc::new(Mutex::new(store));
    let mut transcript = locked(&store).unwrap().load(summary.id).unwrap();
    let cancel = AtomicBool::new(false);
    let result =
        continue_in_new_context(&store, &summary, &mut transcript, 2, OLD, &cancel, |_| {
            cancel.store(true, Ordering::Relaxed);
            ("Late summary".into(), true)
        });
    assert_eq!(result, Err("Stopped".into()));
    let db = locked(&store).unwrap();
    assert_eq!(db.load(summary.id).unwrap().rows.len(), 2);
    assert_eq!(transcript.rows.len(), 2);
    assert_eq!(
        db.mono_session(summary.id)
            .unwrap()
            .unwrap()
            .provider_id
            .as_deref(),
        Some(OLD)
    );
    assert!(
        provider_files::retired_sessions(&db, summary.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_summary_that_cannot_be_made_falls_back_to_the_rotation_brief() {
    let fixture = Fixture::new("fallback");
    let mut store = Store::open_monocode(&fixture.0.join("sessions.db")).unwrap();
    let summary = session_with_history(&mut store, fixture.0.to_str().unwrap(), "claude");
    let store: Database = Arc::new(Mutex::new(store));
    let mut transcript = locked(&store).unwrap().load(summary.id).unwrap();
    let before = transcript.rows.clone();
    // The provider call failed: `summarize` answers the deterministic brief itself.
    continue_in_new_context(
        &store,
        &summary,
        &mut transcript,
        2,
        OLD,
        &AtomicBool::new(false),
        |rows| (monocode_core::mono::rotation_brief(rows), false),
    )
    .unwrap();
    let saved = locked(&store).unwrap().load(summary.id).unwrap();
    let brief = compaction::brief(&saved.rows);
    assert!(brief.contains("Plan the release"), "{brief}");
    assert!(brief.contains("Start with the notes."), "{brief}");
    assert_eq!(&saved.rows[..2], &before[..], "the saved chat stays whole");
}

#[test]
fn only_a_claude_session_missing_from_its_account_home_counts_as_gone() {
    let fixture = Fixture::new("gone");
    let account = monocode_core::accounts::Profile::new("work", &fixture.0);
    let home = account.home(Kind::Claude).unwrap();
    let project = home.join("projects").join("-repo");
    std::fs::create_dir_all(&project).unwrap();
    assert!(provider_session_gone("claude", &account, "/repo", OLD));
    std::fs::write(project.join(format!("{OLD}.jsonl")), "{}\n").unwrap();
    assert!(!provider_session_gone("claude", &account, "/repo", OLD));
    // The other harnesses are not told apart by files: their resume error decides.
    std::fs::remove_file(project.join(format!("{OLD}.jsonl"))).unwrap();
    assert!(!provider_session_gone("codex", &account, "/repo", OLD));
}

/// A Codex that has lost the thread it is asked to resume and starts a new one on request. It
/// logs the methods it gets and every prompt, next to itself.
fn lost_thread_provider(dir: &std::path::Path) -> PathBuf {
    let binary = dir.join("mock-codex");
    std::fs::write(
        &binary,
        r#"#!/usr/bin/env python3
import json, os, sys
log = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'calls.jsonl')
def send(value):
    print(json.dumps(value), flush=True)
def note(entry):
    with open(log, 'a') as f:
        f.write(json.dumps(entry) + '\n')
for line in sys.stdin:
    value = json.loads(line)
    method = value.get('method')
    if method == 'initialize':
        send({'id': value['id'], 'result': {}})
    elif method == 'thread/resume':
        note({'method': method})
        send({'id': value['id'], 'error': {'code': -32600, 'message': 'thread not found: ' + value['params']['threadId']}})
        break
    elif method == 'thread/start':
        note({'method': method})
        send({'id': value['id'], 'result': {'thread': {'id': 'fresh-thread'}}})
    elif method == 'turn/start':
        note({'method': method, 'input': json.dumps(value['params']['input'])})
        send({'id': value['id'], 'result': {'turn': {'id': 'turn'}}})
        send({'method': 'item/agentMessage/delta', 'params': {'itemId': 'a', 'delta': 'Fresh answer'}})
        send({'method': 'turn/completed', 'params': {'turn': {'status': 'completed'}}})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
    binary
}

#[test]
fn a_resume_that_cannot_find_the_thread_retries_once_in_a_new_context_for_both_chat_types() {
    for chat_type in [ChatType::Single, ChatType::Threads] {
        let fixture = Fixture::new("resume");
        let binary = lost_thread_provider(&fixture.0);
        let mut store = Store::open_monocode(&fixture.0.join("sessions.db")).unwrap();
        let summary = session_with_history(&mut store, fixture.0.to_str().unwrap(), "codex");
        let session = summary.id;
        let store: Database = Arc::new(Mutex::new(store));
        let (updates, receive) = async_channel::unbounded();
        let (_controls, control_rx) = std::sync::mpsc::channel();
        let mono = Mono {
            chat_type,
            ..Default::default()
        };
        run_turn_using(
            TurnInput {
                summary,
                prompt: "What next?".into(),
                settings: Settings {
                    mono: Some(monocode_core::agent::MonoContext {
                        mono,
                        root: fixture.0.clone(),
                        executable: PathBuf::from("/bin/app"),
                        browser_database: None,
                        role: Default::default(),
                    }),
                    ..Default::default()
                },
            },
            control_rx,
            store.clone(),
            Arc::new(AtomicBool::new(false)),
            updates,
            |_| Some(binary.clone()),
        );
        let last = std::iter::from_fn(|| receive.try_recv().ok())
            .last()
            .expect("a final update");
        assert!(last.finished, "{chat_type:?}");
        assert!(
            !last.status.contains("no longer has"),
            "{chat_type:?}: the turn went on instead of failing: {}",
            last.status
        );
        let calls: Vec<serde_json::Value> = std::fs::read_to_string(fixture.0.join("calls.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let methods: Vec<&str> = calls
            .iter()
            .map(|call| call["method"].as_str().unwrap())
            .collect();
        assert_eq!(
            methods,
            ["thread/resume", "thread/start", "turn/start"],
            "{chat_type:?}: one resume, then one fresh session"
        );
        let prompt = calls[2]["input"].as_str().unwrap();
        assert!(prompt.contains("What next?"), "{chat_type:?}: {prompt}");
        assert!(
            prompt.contains("Plan the release") && prompt.contains("Start with the notes."),
            "{chat_type:?}: the fresh session is told the earlier chat: {prompt}"
        );
        let saved = locked(&store).unwrap().load(session).unwrap();
        let marker = compaction::last_marker(&saved.rows).expect("the point is marked");
        let order: Vec<&str> = saved.rows[2..]
            .iter()
            .map(|row| row.role.as_str())
            .collect();
        assert_eq!(
            order,
            ["user", "mono-card", "assistant"],
            "{chat_type:?}: no empty working row before the card"
        );
        assert_eq!(
            marker.upto, 4,
            "{chat_type:?}: after the prompt, before the answer"
        );
        assert_eq!(
            saved.rows.last().map(|row| row.text.as_str()),
            Some("Fresh answer"),
            "{chat_type:?}"
        );
        let db = locked(&store).unwrap();
        assert_eq!(
            provider_files::retired_sessions(&db, session)
                .unwrap()
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            vec![OLD],
            "{chat_type:?}: the lost session is retired"
        );
        assert_eq!(
            db.mono_session(session)
                .unwrap()
                .unwrap()
                .provider_id
                .as_deref(),
            Some("fresh-thread"),
            "{chat_type:?}"
        );
    }
}
