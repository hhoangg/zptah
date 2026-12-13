//! Threads whose provider session is gone (spec 6.2). The runtime does not branch on a Mono's
//! chat type: a Single Mono's permanent thread and a Threads Mono's thread both run through
//! `run_turn_using`, so the turn tests build the Mono of each type and run the same turn.
use super::*;
use monocode_core::mono::{ChatType, Mono, compaction, provider_files};
use std::{os::unix::fs::PermissionsExt, path::PathBuf};

const OLD: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";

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
    let none = std::collections::HashMap::new();
    let home = account.home(Kind::Claude).unwrap();
    let project = home.join("projects").join("-repo");
    std::fs::create_dir_all(&project).unwrap();
    assert!(
        !provider_session_gone("claude", &account, &none, "/repo", OLD),
        "a projects folder with no transcript is unknown, not gone"
    );
    std::fs::write(project.join(format!("{OTHER}.jsonl")), "{}\n").unwrap();
    assert!(provider_session_gone(
        "claude", &account, &none, "/repo", OLD
    ));
    std::fs::write(project.join(format!("{OLD}.jsonl")), "{}\n").unwrap();
    assert!(!provider_session_gone(
        "claude", &account, &none, "/repo", OLD
    ));
    // The other harnesses are not told apart by files: their resume error decides.
    std::fs::remove_file(project.join(format!("{OLD}.jsonl"))).unwrap();
    assert!(!provider_session_gone(
        "codex", &account, &none, "/repo", OLD
    ));
}

#[test]
fn a_thread_that_switches_account_finds_its_session_gone_under_the_new_one() {
    // The thread's own account switch leaves its provider session where it was: under the
    // account it moves to the session is not found, and the turn continues from a summary.
    let fixture = Fixture::new("switched");
    let none = std::collections::HashMap::new();
    let (old, new) = (
        monocode_core::accounts::Profile::new("old", &fixture.0),
        monocode_core::accounts::Profile::new("new", &fixture.0),
    );
    for (account, files) in [(&old, [OLD, OTHER]), (&new, [OTHER, OTHER])] {
        let project = account
            .home(Kind::Claude)
            .unwrap()
            .join("projects")
            .join("-repo");
        std::fs::create_dir_all(&project).unwrap();
        for id in files {
            std::fs::write(project.join(format!("{id}.jsonl")), "{}\n").unwrap();
        }
    }
    assert!(!provider_session_gone("claude", &old, &none, "/repo", OLD));
    assert!(provider_session_gone("claude", &new, &none, "/repo", OLD));
}

#[test]
fn the_config_dir_of_the_sessions_environment_decides_where_claude_keeps_its_sessions() {
    let fixture = Fixture::new("config-dir");
    let default = monocode_core::accounts::Profile::default();
    let config = fixture.0.join("mono-claude");
    let project = config.join("projects").join("-repo");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join(format!("{OTHER}.jsonl")), "{}\n").unwrap();
    let env = std::collections::HashMap::from([(
        "CLAUDE_CONFIG_DIR".to_owned(),
        config.to_string_lossy().into_owned(),
    )]);
    assert!(
        provider_session_gone("claude", &default, &env, "/repo", OLD),
        "its folder holds transcripts and not this one"
    );
    std::fs::write(project.join(format!("{OLD}.jsonl")), "{}\n").unwrap();
    assert!(
        !provider_session_gone("claude", &default, &env, "/repo", OLD),
        "the session is in the folder the Mono's own environment names"
    );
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

/// What a summary reads in these tests: no provider is called.
fn injected_summary(
    _: Kind,
    _: &std::path::Path,
    _: Option<String>,
    _: &monocode_core::accounts::Profile,
    rows: &[Row],
    _: Arc<AtomicBool>,
) -> (String, bool) {
    assert_eq!(rows.len(), 2, "the summary reads the saved transcript");
    ("Injected summary of the release plan.".into(), true)
}

fn mono_settings(chat_type: ChatType, root: &std::path::Path) -> (Mono, Settings) {
    let mono = Mono {
        chat_type,
        ..Default::default()
    };
    let settings = Settings {
        mono: Some(monocode_core::agent::MonoContext {
            mono: mono.clone(),
            root: root.to_path_buf(),
            executable: PathBuf::from("/bin/app"),
            browser_database: None,
            role: Default::default(),
        }),
        ..Default::default()
    };
    (mono, settings)
}

/// One turn of a Mono whose Codex thread is lost, run once in a new context.
struct LostRun {
    _fixture: Fixture,
    store: Database,
    session: i64,
    updates: Vec<Update>,
    calls: Vec<serde_json::Value>,
    mono: Mono,
}

fn lost_thread_run(name: &str, chat_type: ChatType) -> LostRun {
    lost_thread_run_with(name, chat_type, "What next?", |_, _| {})
}

/// [`lost_thread_run`] with the user's prompt given and the project folder and settings open to
/// the test (files to attach or mention, other settings).
fn lost_thread_run_with(
    name: &str,
    chat_type: ChatType,
    prompt: &str,
    prepare: impl FnOnce(&std::path::Path, &mut Settings),
) -> LostRun {
    let fixture = Fixture::new(name);
    let binary = lost_thread_provider(&fixture.0);
    let mut store = Store::open_monocode(&fixture.0.join("sessions.db")).unwrap();
    let summary = session_with_history(&mut store, fixture.0.to_str().unwrap(), "codex");
    let session = summary.id;
    let store: Database = Arc::new(Mutex::new(store));
    let (updates, receive) = async_channel::unbounded();
    let (_controls, control_rx) = std::sync::mpsc::channel();
    let (mono, mut settings) = mono_settings(chat_type, &fixture.0);
    prepare(&fixture.0, &mut settings);
    run_turn_summarizing(
        TurnInput {
            summary,
            prompt: prompt.into(),
            settings,
        },
        control_rx,
        store.clone(),
        Arc::new(AtomicBool::new(false)),
        updates,
        |_| Some(binary.clone()),
        injected_summary,
    );
    let calls = std::fs::read_to_string(fixture.0.join("calls.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    LostRun {
        updates: std::iter::from_fn(|| receive.try_recv().ok()).collect(),
        _fixture: fixture,
        store,
        session,
        calls,
        mono,
    }
}

#[test]
fn a_resume_that_cannot_find_the_thread_retries_once_in_a_new_context_for_both_chat_types() {
    for chat_type in [ChatType::Single, ChatType::Threads] {
        let run = lost_thread_run("resume", chat_type);
        let last = run.updates.last().expect("a final update");
        assert!(last.finished, "{chat_type:?}");
        assert!(
            !last.status.contains("no longer has"),
            "{chat_type:?}: the turn went on instead of failing: {}",
            last.status
        );
        let methods: Vec<&str> = run
            .calls
            .iter()
            .map(|call| call["method"].as_str().unwrap())
            .collect();
        assert_eq!(
            methods,
            ["thread/resume", "thread/start", "turn/start"],
            "{chat_type:?}: one resume, then one fresh session"
        );
        let prompt = run.calls[2]["input"].as_str().unwrap();
        assert!(prompt.contains("What next?"), "{chat_type:?}: {prompt}");
        assert!(
            prompt.contains("Injected summary of the release plan."),
            "{chat_type:?}: the fresh session is told the injected summary: {prompt}"
        );
        let saved = locked(&run.store).unwrap().load(run.session).unwrap();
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
            saved.rows.last().map(|row| row.text.as_str()),
            Some("Fresh answer"),
            "{chat_type:?}"
        );
        let db = locked(&run.store).unwrap();
        assert_eq!(
            provider_files::retired_sessions(&db, run.session)
                .unwrap()
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            vec![OLD],
            "{chat_type:?}: the lost session is retired"
        );
        assert_eq!(
            db.mono_session(run.session)
                .unwrap()
                .unwrap()
                .provider_id
                .as_deref(),
            Some("fresh-thread"),
            "{chat_type:?}"
        );
    }
}

#[test]
fn the_retry_card_covers_the_rows_before_the_prompt_and_not_the_prompt() {
    let run = lost_thread_run("marker", ChatType::Threads);
    let saved = locked(&run.store).unwrap().load(run.session).unwrap();
    let marker = compaction::last_marker(&saved.rows).expect("the point is marked");
    assert_eq!(
        marker.upto, 2,
        "the summary read the two rows before the prompt, not the prompt"
    );
    // Later transcripts and briefs keep the prompt, which the summary does not hold.
    let text = compaction::transcript_text(&saved.rows, compaction::TRANSCRIPT_BUDGET);
    assert!(text.contains("User: What next?"), "{text}");
    assert!(
        !text.contains("Plan the release"),
        "the summarized rows are not read twice: {text}"
    );
    let brief = compaction::brief(&saved.rows);
    assert!(brief.contains("What next?"), "{brief}");
}

#[test]
fn the_receipt_of_a_retried_turn_stays_keyed_after_its_prompt_like_the_stores_projection() {
    let run = lost_thread_run("receipt", ChatType::Single);
    let saved = locked(&run.store).unwrap().load(run.session).unwrap();
    // Rows: two of history, the prompt (2), the card (3) and the answer (4).
    assert_eq!(saved.rows[2].role, "user");
    assert_eq!(saved.rows[3].role, "mono-card");
    let settings = locked(&run.store)
        .unwrap()
        .agent_settings(run.session)
        .unwrap()
        .unwrap_or_default();
    let keys: Vec<usize> = settings.turns.keys().copied().collect();
    assert_eq!(
        keys,
        vec![3],
        "one receipt, keyed where a reload keys it; the view puts it on the answer after the card"
    );
}

#[test]
fn the_retry_carries_the_intro_once_and_the_rules_where_the_provider_takes_them() {
    let run = lost_thread_run("intro", ChatType::Threads);
    let prompt = run.calls[2]["input"].as_str().unwrap();
    assert_eq!(
        prompt.matches("<monocode_context>").count(),
        1,
        "the intro is not repeated: {prompt}"
    );
    assert_eq!(prompt.matches("<local_time>").count(), 1, "{prompt}");
    // Codex holds the rules as developer instructions of the new thread, as on a first turn.
    let rules = monocode_core::mono::instructions(&run.mono, std::path::Path::new("/bin/app"));
    assert!(
        !prompt.contains(&rules),
        "the rules are not in the message of a provider that takes them in its system prompt"
    );
}

/// A Codex that has lost its thread and, in the new one, asks to run a command and waits for the
/// answer. It logs the methods it gets and the decision it is given.
fn approving_provider(dir: &std::path::Path) -> PathBuf {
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
        note({'method': method})
        send({'id': value['id'], 'result': {'turn': {'id': 'turn'}}})
        send({'id': 'ap1', 'method': 'item/commandExecution/requestApproval', 'params': {'command': 'ls', 'itemId': 'c'}})
    elif method == 'turn/steer':
        note({'method': method})
        send({'id': value['id'], 'result': {}})
    elif value.get('id') == 'ap1':
        note({'method': 'approval', 'decision': value['result']['decision']})
        send({'method': 'item/agentMessage/delta', 'params': {'itemId': 'a', 'delta': 'Done'}})
        send({'method': 'turn/completed', 'params': {'turn': {'status': 'completed'}}})
        break
"#,
    )
    .unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
    binary
}

#[test]
fn the_retry_of_a_lost_session_can_still_be_answered_and_accepts_follow_ups() {
    for chat_type in [ChatType::Single, ChatType::Threads] {
        let fixture = Fixture::new("controls");
        let binary = approving_provider(&fixture.0);
        let mut store = Store::open_monocode(&fixture.0.join("sessions.db")).unwrap();
        let summary = session_with_history(&mut store, fixture.0.to_str().unwrap(), "codex");
        let store: Database = Arc::new(Mutex::new(store));
        let (updates, receive) = async_channel::unbounded();
        let (controls, control_rx) = std::sync::mpsc::channel();
        let (_, settings) = mono_settings(chat_type, &fixture.0);
        let worker = std::thread::spawn(move || {
            run_turn_summarizing(
                TurnInput {
                    summary,
                    prompt: "What next?".into(),
                    settings,
                },
                control_rx,
                store,
                Arc::new(AtomicBool::new(false)),
                updates,
                |_| Some(binary),
                injected_summary,
            );
        });
        let mut asked = Vec::new();
        let mut delivered = Vec::new();
        let mut answered = false;
        // The UI answers when the card arrives, as the user would.
        while let Ok(update) = receive.recv_blocking() {
            asked.extend(update.approvals.iter().map(|a| a.id.clone()));
            // The final update repeats what the earlier ones carried.
            for id in &update.follow_up_delivered {
                if !delivered.contains(id) {
                    delivered.push(id.clone());
                }
            }
            if !answered && let Some(id) = update.approvals.first().map(|a| a.id.clone()) {
                answered = true;
                controls
                    .send(Control {
                        id: "follow-up".into(),
                        decision: monocode_core::agent::Decision::Steer(
                            monocode_core::follow_up::Message {
                                id: "follow-up".into(),
                                text: "Also this".into(),
                                steer: true,
                                ..Default::default()
                            },
                        ),
                    })
                    .unwrap();
                controls
                    .send(Control {
                        id,
                        decision: monocode_core::agent::Decision::Allow,
                    })
                    .unwrap();
            }
        }
        worker.join().unwrap();
        assert_eq!(
            asked.len(),
            1,
            "{chat_type:?}: the approval of the retry reached the UI"
        );
        assert_eq!(
            delivered,
            ["follow-up"],
            "{chat_type:?}: the follow-up typed during the retry was accepted"
        );
        let calls: Vec<serde_json::Value> = std::fs::read_to_string(fixture.0.join("calls.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(
            calls
                .iter()
                .any(|c| c["method"] == "approval" && c["decision"] == "accept"),
            "{chat_type:?}: the provider got the user's answer, not an automatic denial: {calls:?}"
        );
        assert!(
            calls.iter().any(|c| c["method"] == "turn/steer"),
            "{chat_type:?}: the provider got the follow-up"
        );
    }
}

#[test]
fn a_stop_during_the_summary_before_a_turn_still_delivers_the_users_message() {
    let fixture = Fixture::new("stop-summary");
    let mut store = Store::open_monocode(&fixture.0.join("sessions.db")).unwrap();
    let summary = session_with_history(&mut store, fixture.0.to_str().unwrap(), "claude");
    let session = summary.id;
    // The projects folder holds other sessions but not this one: it is gone.
    let config = fixture.0.join("claude-config");
    let project = config.join("projects").join("-repo");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join(format!("{OTHER}.jsonl")), "{}\n").unwrap();
    let store: Database = Arc::new(Mutex::new(store));
    let (updates, receive) = async_channel::unbounded();
    let (_controls, control_rx) = std::sync::mpsc::channel();
    let (_, mut settings) = mono_settings(ChatType::Threads, &fixture.0);
    settings.environment.insert(
        "CLAUDE_CONFIG_DIR".into(),
        config.to_string_lossy().into_owned(),
    );
    settings.mono_message_id = Some("queued-message".into());
    run_turn_summarizing(
        TurnInput {
            summary,
            prompt: "What next?".into(),
            settings,
        },
        control_rx,
        store.clone(),
        Arc::new(AtomicBool::new(false)),
        updates,
        |_| None,
        // The user presses Stop while the summary is made.
        |_, _, _, _, _, cancel| {
            cancel.store(true, Ordering::Relaxed);
            ("Late summary".into(), true)
        },
    );
    let updates: Vec<Update> = std::iter::from_fn(|| receive.try_recv().ok()).collect();
    let last = updates.last().expect("a final update");
    assert!(last.finished);
    assert_eq!(
        last.delivered.as_deref(),
        Some("queued-message"),
        "the message is taken, so it is neither lost nor sent again"
    );
    let saved = locked(&store).unwrap().load(session).unwrap();
    assert_eq!(saved.rows[2].role, "user");
    assert_eq!(saved.rows[2].text, "What next?");
    assert!(compaction::last_marker(&saved.rows).is_none());
    let db = locked(&store).unwrap();
    assert_eq!(
        db.mono_session(session)
            .unwrap()
            .unwrap()
            .provider_id
            .as_deref(),
        Some(OLD),
        "the stopped turn changed nothing about the session"
    );
}

/// A Claude Code that has lost the session it is asked to resume. It logs each launch's arguments
/// and the first message it is sent, next to itself.
fn lost_claude_provider(dir: &std::path::Path) -> PathBuf {
    let binary = dir.join("mock-claude");
    std::fs::write(
        &binary,
        r#"#!/usr/bin/env python3
import json, os, sys
log = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'launches.jsonl')
def send(value):
    print(json.dumps(value), flush=True)
line = ''
for raw in sys.stdin:
    message = json.loads(raw)
    if message.get('type') == 'control_request':
        send({'type': 'control_response', 'response': {'subtype': 'success', 'request_id': message['request_id'], 'response': {}}})
    elif message.get('type') == 'user':
        line = raw
        break
with open(log, 'a') as f:
    f.write(json.dumps({'args': sys.argv[1:], 'input': line}) + '\n')
if '--resume' in sys.argv:
    send({'type': 'result', 'subtype': 'error_during_execution', 'is_error': True, 'num_turns': 0, 'result': 'No conversation found with session ID: ' + sys.argv[sys.argv.index('--resume') + 1]})
else:
    send({'type': 'result', 'subtype': 'success', 'is_error': False, 'num_turns': 1, 'result': 'Fresh answer'})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
    binary
}

#[test]
fn a_claude_retry_gets_its_rules_from_the_system_prompt_and_the_intro_once() {
    let fixture = Fixture::new("claude-intro");
    let binary = lost_claude_provider(&fixture.0);
    let mut store = Store::open_monocode(&fixture.0.join("sessions.db")).unwrap();
    let summary = session_with_history(&mut store, fixture.0.to_str().unwrap(), "claude");
    let store: Database = Arc::new(Mutex::new(store));
    let (updates, receive) = async_channel::unbounded();
    let (_controls, control_rx) = std::sync::mpsc::channel();
    let (mono, mut settings) = mono_settings(ChatType::Threads, &fixture.0);
    // No Claude config folder: the session is not known to be gone, so the resume is tried.
    settings.environment.insert(
        "CLAUDE_CONFIG_DIR".into(),
        fixture.0.join("no-config").to_string_lossy().into_owned(),
    );
    run_turn_summarizing(
        TurnInput {
            summary,
            prompt: "What next?".into(),
            settings,
        },
        control_rx,
        store,
        Arc::new(AtomicBool::new(false)),
        updates,
        |_| Some(binary.clone()),
        injected_summary,
    );
    let last = std::iter::from_fn(|| receive.try_recv().ok())
        .last()
        .expect("a final update");
    assert!(last.finished, "{}", last.status);
    let launches: Vec<serde_json::Value> =
        std::fs::read_to_string(fixture.0.join("launches.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
    assert_eq!(
        launches.len(),
        2,
        "one resume, then one fresh session: {}",
        last.status
    );
    let args = launches[1]["args"].to_string();
    let input = launches[1]["input"].as_str().unwrap();
    assert!(
        !args.contains("--resume") && args.contains("--append-system-prompt"),
        "{args}"
    );
    // Claude always gets the rules with the process, so the message must not repeat them.
    let rules = monocode_core::mono::instructions(&mono, std::path::Path::new("/bin/app"));
    let escaped = serde_json::to_string(&rules).unwrap();
    let escaped = &escaped[1..escaped.len() - 1];
    assert!(
        args.contains(escaped)
            || launches[1]["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a.as_str().is_some_and(|a| a.contains(&rules))),
        "the rules are in the system prompt: {args}"
    );
    assert!(
        !input.contains(escaped),
        "rules repeated in the message: {input}"
    );
    assert_eq!(input.matches("<monocode_context>").count(), 1, "{input}");
    assert!(
        input.contains("Injected summary of the release plan."),
        "{input}"
    );
}

#[test]
fn the_retry_keeps_the_attachments_and_mentioned_files_of_the_first_prompt() {
    for chat_type in [ChatType::Single, ChatType::Threads] {
        let run = lost_thread_run_with(
            "retry-steps",
            chat_type,
            "What next? Read @notes.txt",
            |dir, settings| {
                std::fs::write(dir.join("notes.txt"), "mentioned").unwrap();
                std::fs::write(dir.join("attached.txt"), "ATTACHED-BODY").unwrap();
                settings.attachments = vec![dir.join("attached.txt")];
            },
        );
        let methods: Vec<&str> = run
            .calls
            .iter()
            .map(|call| call["method"].as_str().unwrap())
            .collect();
        assert_eq!(
            methods,
            ["thread/resume", "thread/start", "turn/start"],
            "{chat_type:?}: the turn was retried"
        );
        // The provider logs the input as JSON; read the message text out of it.
        let wire: serde_json::Value =
            serde_json::from_str(run.calls[2]["input"].as_str().unwrap()).unwrap();
        let input = wire[0]["text"].as_str().unwrap();
        assert!(
            input.contains("<attached_file>\nATTACHED-BODY\n</attached_file>"),
            "{chat_type:?}: the retry lost the text attachment: {input}"
        );
        assert!(
            input.contains("Referenced project file:") && input.contains("notes.txt"),
            "{chat_type:?}: the retry lost the mentioned file: {input}"
        );
        assert!(
            input.contains("Injected summary of the release plan."),
            "{chat_type:?}: the retry still carries the summary: {input}"
        );
    }
}

#[test]
fn the_receipt_of_a_retried_turn_holds_the_intro_the_fresh_session_got() {
    let run = lost_thread_run("receipt-hash", ChatType::Threads);
    let receipt: serde_json::Value = serde_json::from_str(
        &locked(&run.store)
            .unwrap()
            .setting(&format!("mono-context:{}", run.session))
            .unwrap()
            .expect("the receipt is saved"),
    )
    .unwrap();
    let root = run._fixture.0.clone();
    let files = monocode_core::mono::load_files(&root, &run.mono).unwrap();
    let emoji = monocode_core::mono::emoji::turn_block(
        &monocode_core::mono::emoji::dir_for_root(&root),
        &run.mono.emoji,
    );
    let intro = |in_system| {
        monocode_core::mono::files::content_hash(&monocode_core::mono::context(
            &run.mono,
            &files,
            std::path::Path::new("/bin/app"),
            in_system,
            emoji.as_deref(),
        ))
    };
    // Codex holds the rules in the system prompt of the fresh thread, so that is what was sent.
    assert_eq!(receipt["provider"], "fresh-thread");
    assert_eq!(receipt["hash"], intro(true));
    assert_ne!(
        receipt["hash"],
        intro(false),
        "not the first attempt's message, which carried the rules"
    );
}

/// Starts of the relay on the calling thread across one turn of a Mono or a plain session.
fn relays_of_a_turn(name: &str, mono: bool, provider_id: Option<&str>) -> usize {
    let fixture = Fixture::new(name);
    let binary = lost_thread_provider(&fixture.0);
    let mut store = Store::open_monocode(&fixture.0.join("sessions.db")).unwrap();
    let mut summary = session_with_history(&mut store, fixture.0.to_str().unwrap(), "codex");
    if provider_id.is_none() {
        store.reset_provider_id(summary.id).unwrap();
        summary.provider_id = None;
    }
    let store: Database = Arc::new(Mutex::new(store));
    let (updates, _receive) = async_channel::unbounded();
    let (_controls, control_rx) = std::sync::mpsc::channel();
    let settings = if mono {
        mono_settings(ChatType::Threads, &fixture.0).1
    } else {
        Settings::default()
    };
    control_relay::STARTED.with(|started| started.set(0));
    run_turn_summarizing(
        TurnInput {
            summary,
            prompt: "Hello".into(),
            settings,
        },
        control_rx,
        store,
        Arc::new(AtomicBool::new(false)),
        updates,
        |_| Some(binary),
        injected_summary,
    );
    control_relay::STARTED.with(|started| started.get())
}

#[test]
fn only_a_mono_turn_that_resumes_a_session_gets_a_control_relay() {
    assert_eq!(
        relays_of_a_turn("relay-resumed", true, Some(OLD)),
        1,
        "a resumed Mono turn can be retried"
    );
    assert_eq!(
        relays_of_a_turn("relay-new", true, None),
        0,
        "a Mono turn that starts a session cannot be retried"
    );
    assert_eq!(
        relays_of_a_turn("relay-plain", false, Some(OLD)),
        0,
        "a plain session is never retried"
    );
}

/// A Pi that has lost the session it is asked to resume (`--session`) and, in a new one, answers
/// a prompt. It logs the launch arguments and the prompt it gets, next to itself.
fn lost_pi_provider(dir: &std::path::Path) -> PathBuf {
    let binary = dir.join("mock-pi");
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
resumed = '--session' in sys.argv
note({'launch': sys.argv[1:]})
for line in sys.stdin:
    value = json.loads(line)
    kind = value.get('type')
    reply = {'type': 'response', 'id': value['id'], 'command': kind, 'success': True}
    if kind == 'get_state':
        if resumed:
            reply.update(success=False, error='No conversation found with session ID: ' + sys.argv[sys.argv.index('--session') + 1])
            send(reply)
            break
        reply['data'] = {'sessionId': 'fresh-pi'}
    elif kind == 'get_commands':
        reply['data'] = {'commands': []}
    elif kind == 'prompt':
        note({'prompt': value['message']})
        send(reply)
        send({'type': 'agent_start'})
        send({'type': 'message_start', 'message': {'role': 'assistant'}})
        send({'type': 'message_update', 'assistantMessageEvent': {'type': 'text_delta', 'delta': 'Fresh answer'}})
        send({'type': 'agent_end'})
        continue
    elif kind == 'get_session_stats':
        reply['data'] = {'contextUsage': {'tokens': 10, 'contextWindow': 1000}}
        send(reply)
        break
    send(reply)
"#,
    )
    .unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
    binary
}

#[test]
fn the_retry_of_a_turn_that_introduces_visuals_carries_the_intro_and_remembers_the_new_session() {
    let fixture = Fixture::new("retry-visual");
    let binary = lost_pi_provider(&fixture.0);
    let mut store = Store::open_monocode(&fixture.0.join("sessions.db")).unwrap();
    let summary = session_with_history(&mut store, fixture.0.to_str().unwrap(), "pi");
    let session = summary.id;
    let store: Database = Arc::new(Mutex::new(store));
    let (updates, receive) = async_channel::unbounded();
    let (_controls, control_rx) = std::sync::mpsc::channel();
    let (_, settings) = mono_settings(ChatType::Threads, &fixture.0);
    run_turn_summarizing(
        TurnInput {
            summary,
            prompt: "What next?".into(),
            settings,
        },
        control_rx,
        store.clone(),
        Arc::new(AtomicBool::new(false)),
        updates,
        |_| Some(binary.clone()),
        injected_summary,
    );
    let last = std::iter::from_fn(|| receive.try_recv().ok())
        .last()
        .expect("a final update");
    assert!(last.finished && last.status == "Ready", "{}", last.status);
    let calls: Vec<serde_json::Value> = std::fs::read_to_string(fixture.0.join("calls.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let prompts: Vec<&str> = calls
        .iter()
        .filter_map(|call| call["prompt"].as_str())
        .collect();
    assert_eq!(
        prompts.len(),
        1,
        "only the fresh session got a prompt: {calls:?}"
    );
    assert!(
        prompts[0].contains("Optional native visuals are available"),
        "the new session is told about visuals: {}",
        prompts[0]
    );
    assert!(prompts[0].contains("What next?"), "{}", prompts[0]);
    assert!(
        prompts[0].contains("Injected summary of the release plan."),
        "{}",
        prompts[0]
    );
    // What the new session was told is what is remembered for it.
    let receipt = locked(&store)
        .unwrap()
        .setting(&format!("visual-discovery:{session}:pi:default"))
        .unwrap()
        .expect("the introduction is remembered");
    assert!(receipt.contains("fresh-pi"), "{receipt}");
}
