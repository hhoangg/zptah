use super::*;
use crate::mono::browser::BROWSER_TABLES;
use crate::mono::habits::{Habit, Run, Schedule};
use crate::mono::peers::PeerMessage;
use crate::mono::{browser, heartbeat, Subsessions};
use crate::mono::{ChatType, Document, Launch, Message};
use std::sync::mpsc;

fn temp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn browser_store(dir: &Path) -> MonoBrowserStore {
    let path = dir.join("browser.sqlite");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(BROWSER_TABLES).unwrap();
    MonoBrowserStore::at(path)
}

fn defaults() -> ChatDefaults {
    ChatDefaults {
        harness: Some("codex".into()),
        model: Some("gpt-x".into()),
        effort: Some("high".into()),
        account: Some("acct-1".into()),
        access: None,
    }
}

/// A source Mono with every field the clone copies set to a non-default value, and every
/// field it must not copy set too.
fn busy_source(roster: &mut Roster) -> String {
    roster.create(vec!["/code/app".into()]);
    roster.create(vec![]);
    let id = roster.monos[0].id.clone();
    let m = roster.get_mut(&id).unwrap();
    m.name = "Scout".into();
    m.projects = vec!["/code/app".into(), "/code/other".into()];
    m.show_started_sessions_in_sidebar = true;
    m.use_sidebar_folders = true;
    m.background = Some(Default::default());
    m.subsessions = Some(Subsessions {
        harness: Some("claude".into()),
        model: Some("m1".into()),
        effort: Some("low".into()),
        account: Some("acct-2".into()),
    });
    m.emoji.enabled = false;
    m.badge_emoji = Some("🦊".into());
    m.browser = Some(browser::MonoBrowser {
        enabled: true,
        ardia_profile: "profile-1".into(),
        ardia_profile_name: "Work".into(),
        allowed_origins: vec!["https://a.example".into()],
        ..Default::default()
    });
    m.accept_peer_messages = false;
    m.hidden = true;
    m.heartbeat_minutes = 45;
    m.chat_defaults = Some(ChatDefaults {
        harness: Some("old".into()),
        ..Default::default()
    });
    m.session_id = Some(9);
    m.unavailable_session = Some("gone".into());
    m.launches.push(Launch {
        session_id: 3,
        cwd: "/x".into(),
        title: "t".into(),
        harness: "claude".into(),
        model: None,
        origin_turn: 0,
        notify_on_complete: false,
        completed: false,
        dismissed: false,
        each: false,
        visible: false,
        origin: None,
        thread: None,
    });
    m.documents.push(Document {
        id: "d".into(),
        kind: "note".into(),
        title: "t".into(),
        summary: "s".into(),
        body: "b".into(),
        created_at: 1,
        updated_at: 1,
    });
    m.desktop_document_ids = vec!["d".into()];
    m.desktop_launch_ids = vec![3];
    m.outbox.push(Message {
        id: "o".into(),
        text: "hi".into(),
        sent_at: None,
        internal: false,
        error: None,
        attachments: vec![],
        thread: None,
    });
    m.pending_reports = vec!["r".into()];
    m.quiet_reports = vec!["q".into()];
    m.seen_rows = 4;
    m.peer_inbox.push(PeerMessage {
        message_id: "pm".into(),
        from: "other".into(),
        depth: 1,
        notify_on_reply: true,
        reply_thread: None,
        target_thread: None,
    });
    m.habit_sessions = vec![5];
    m.legacy_workflow_noticed = true;
    m.normalize();
    id
}

fn habit(name: &str) -> Habit {
    let mut h = Habit::new(name.into(), "Do it".into(), Schedule::default(), 1_000).unwrap();
    h.runs.push(Run {
        at: 5,
        duration_ms: 1,
        outcome: "posted".into(),
        report: Some("r".into()),
        error: None,
    });
    h.last_run_at = Some(5);
    h.last_outcome = Some("posted".into());
    h.last_error = Some("boom".into());
    h.run_requested = true;
    h.running_since = Some(7);
    h
}

fn seed_files(root: &Path, id: &str) {
    files::save(root, id, None, "SOUL.md", "# Soul\n- be kind\n", None).unwrap();
    files::save(root, id, None, "MEMORY.md", "- fact\n", None).unwrap();
    files::save(root, id, None, "memory/topic one.md", "topic text", None).unwrap();
    files::save(root, id, None, "memory/archive.md", "old", None).unwrap();
    habits::update(root, id, |list| {
        list.push(habit("A"));
        list.push(habit("B"));
        Ok(())
    })
    .unwrap();
    files::save(root, id, None, "heartbeat.json", "{\"lastRunAt\":9}", None).unwrap();
}

#[test]
fn every_copied_field_equals_the_source_and_every_other_field_is_default() {
    let temp = temp();
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    seed_files(temp.path(), &id);
    let source = roster.get(&id).unwrap().clone();
    let copy = roster
        .clone_mono(temp.path(), None, &id, "  Scout (copy)  ", Some(defaults()))
        .unwrap()
        .clone();
    assert_eq!(copy.name, "Scout (copy)");
    assert_ne!(copy.id, source.id);
    assert_eq!(copy.projects, source.projects);
    assert_eq!(
        copy.show_started_sessions_in_sidebar,
        source.show_started_sessions_in_sidebar
    );
    assert_eq!(copy.use_sidebar_folders, source.use_sidebar_folders);
    assert_eq!(copy.background, source.background);
    assert_eq!(copy.subsessions, source.subsessions);
    assert_eq!(copy.emoji, source.emoji);
    assert_eq!(copy.badge_emoji, source.badge_emoji);
    assert_eq!(copy.browser, source.browser);
    assert_eq!(copy.accept_peer_messages, source.accept_peer_messages);
    assert_eq!(copy.hidden, source.hidden);
    assert_eq!(copy.heartbeat_minutes, 45);
    assert!(copy.heartbeat_paused);
    assert_eq!(copy.chat_defaults, Some(defaults()));
    assert_eq!(copy.chat_type, ChatType::Single);
    // Not copied: all default.
    let blank = Mono::default();
    assert_eq!(copy.session_id, blank.session_id);
    assert_eq!(copy.unavailable_session, None);
    assert!(copy.launches.is_empty() && copy.documents.is_empty());
    assert!(copy.desktop_document_ids.is_empty() && copy.desktop_launch_ids.is_empty());
    assert!(copy.outbox.is_empty() && copy.pending_reports.is_empty());
    assert!(copy.quiet_reports.is_empty() && copy.peer_inbox.is_empty());
    assert!(copy.habit_sessions.is_empty());
    assert_eq!(copy.seen_rows, 0);
    assert!(!copy.legacy_workflow_noticed);
    // The source is untouched.
    assert_eq!(roster.get(&id).unwrap().session_id, Some(9));
    assert_eq!(roster.get(&id).unwrap().launches.len(), 1);
    // Without live chat settings the source's own defaults are kept.
    let again = prepare(&roster, &id, "x", None, ChatType::Single).unwrap();
    assert_eq!(again.chat_defaults, source.chat_defaults);
}

#[test]
fn soul_memory_and_habits_are_copied_and_the_heartbeat_state_is_not() {
    let temp = temp();
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    seed_files(temp.path(), &id);
    let copy_id = roster
        .clone_mono(temp.path(), None, &id, "Copy", None)
        .unwrap()
        .id
        .clone();
    let read = |rel: &str| files::read(temp.path(), &copy_id, None, rel).unwrap().text;
    assert_eq!(read("SOUL.md").as_deref(), Some("# Soul\n- be kind\n"));
    assert_eq!(read("MEMORY.md").as_deref(), Some("- fact\n"));
    assert_eq!(read("memory/topic one.md").as_deref(), Some("topic text"));
    assert_eq!(read("memory/archive.md").as_deref(), Some("old"));
    assert_eq!(read("heartbeat.json"), None);
    assert_eq!(
        heartbeat::load(temp.path(), &copy_id).unwrap().last_run_at,
        0
    );
    let list = habits::load(temp.path(), &copy_id).unwrap();
    let source_list = habits::load(temp.path(), &id).unwrap();
    assert_eq!(list.len(), 2);
    for (h, original) in list.iter().zip(&source_list) {
        assert_eq!(
            (&h.id, &h.name, &h.instructions),
            (&original.id, &original.name, &original.instructions)
        );
        assert!(!h.enabled);
        assert!(h.runs.is_empty());
        assert_eq!(h.running_since, None);
        assert!(!h.run_requested);
        assert_eq!(h.last_run_at, None);
        assert_eq!(h.last_outcome, None);
        assert_eq!(h.last_error, None);
        assert_eq!(h.next_run_at, 0);
        assert!(!h.due(u64::MAX / 2));
    }
    // The source keeps its habits as they were.
    assert!(source_list.iter().all(|h| h.enabled && h.runs.len() == 1));
    // Resuming recomputes the next run.
    let mut resumed = list[0].clone();
    resumed.set_enabled(true, 5_000).unwrap();
    assert!(resumed.next_run_at > 5_000);
}

#[test]
fn the_browser_rules_row_is_copied_but_secrets_grants_and_audit_are_not() {
    let temp = temp();
    let store = browser_store(temp.path());
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    seed_files(temp.path(), &id);
    store
        .confirm_rules(&id, &["ask: payments".to_string()])
        .unwrap();
    let conn = rusqlite::Connection::open(store.database()).unwrap();
    conn.execute(
        "INSERT INTO mono_browser_grants VALUES(?1,1,'a.example','payment',1)",
        [&id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO mono_browser_audit(mono_id,session_id,ts,tool,url,summary) VALUES(?1,1,1,'t','u','s')",
        [&id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO mono_secrets VALUES(?1,'n',x'00',x'00',1)",
        [&id],
    )
    .unwrap();
    let copy_id = roster
        .clone_mono(temp.path(), Some(&store), &id, "Copy", None)
        .unwrap()
        .id
        .clone();
    assert_eq!(
        store.confirmed_rules(&copy_id),
        Some(vec!["ask: payments".to_string()])
    );
    let row = |mono: &str| -> (String, i64) {
        conn.query_row(
            "SELECT hash, confirmed_at FROM mono_browser_rules WHERE mono_id=?1",
            [mono],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(row(&copy_id), row(&id));
    for table in ["mono_secrets", "mono_browser_audit", "mono_browser_grants"] {
        let count: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE mono_id=?1"),
                [&copy_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
}

#[test]
fn a_write_queued_before_the_clone_is_copied_and_one_queued_after_is_not() {
    let temp = temp();
    let root = temp.path().to_path_buf();
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    seed_files(&root, &id);
    let clone = prepare(&roster, &id, "Copy", None, ChatType::Single).unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    // Everything is queued from this one thread, in this order: gate, write, clone read, write.
    let gate = update_queue::submit(&id, move || {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });
    started_rx.recv().unwrap();
    let (r, i) = (root.clone(), id.clone());
    let before = update_queue::submit(&id, move || {
        files::save(&r, &i, None, "SOUL.md", "before", None).unwrap();
    });
    let read = start_read(&root, &id).unwrap();
    let (r, i) = (root.clone(), id.clone());
    let after = update_queue::submit(&id, move || {
        files::save(&r, &i, None, "SOUL.md", "after", None).unwrap();
    });
    release_tx.send(()).unwrap();
    gate.recv().unwrap().unwrap();
    before.recv().unwrap().unwrap();
    finish_copy(&root, None, &id, &clone, read).unwrap();
    after.recv().unwrap().unwrap();
    let soul = |mono: &str| files::read(&root, mono, None, "SOUL.md").unwrap().text;
    assert_eq!(soul(&clone.id).as_deref(), Some("before"));
    assert_eq!(soul(&id).as_deref(), Some("after"));
}

#[test]
fn a_failed_copy_leaves_no_roster_entry_and_no_folder() {
    let temp = temp();
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    seed_files(temp.path(), &id);
    let before = roster.monos.len();
    // A topic that cannot be written fails halfway, after the soul was written.
    let copied = files::CopiedFiles {
        soul: Some("soul".into()),
        memory: String::new(),
        topics: vec![("bad/name".into(), "x".into())],
        habits: None,
    };
    let err = files::write_new_mono(temp.path(), "new-mono", &copied).unwrap_err();
    assert!(err.contains("Not an agent file"), "{err}");
    assert!(!temp.path().join("new-mono").exists());
    // A source whose habits file cannot be read fails the whole clone.
    std::fs::write(temp.path().join(&id).join("habits.json"), "not json").unwrap();
    let err = roster
        .clone_mono(temp.path(), None, &id, "Copy", None)
        .unwrap_err();
    assert!(err.contains("Cannot read habits"), "{err}");
    assert_eq!(roster.monos.len(), before);
    let folders = std::fs::read_dir(temp.path()).unwrap().count();
    assert_eq!(folders, 1, "only the source folder remains");
    // An existing folder is never touched or removed by a failed create.
    let existing = temp.path().join("taken");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::write(existing.join("keep"), "x").unwrap();
    assert!(files::write_new_mono(temp.path(), "taken", &copied).is_err());
    assert!(existing.join("keep").exists());
}

#[test]
fn the_chief_unknown_monos_and_empty_names_are_refused() {
    let temp = temp();
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    assert_eq!(
        roster
            .clone_mono(temp.path(), None, chief::FILES_ID, "Copy", None)
            .unwrap_err(),
        "The Chief cannot be cloned"
    );
    assert!(copy_files(temp.path(), None, chief::FILES_ID, &Mono::default()).is_err());
    assert!(prepare(&roster, "nope", "Copy", None, ChatType::Single).is_err());
    for name in ["", "   "] {
        assert!(prepare(&roster, &id, name, None, ChatType::Single).is_err());
    }
    assert_eq!(roster.monos.len(), 2);
}

#[test]
fn the_name_is_trimmed_to_forty_characters() {
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    let long = "x".repeat(60);
    assert_eq!(
        prepare(&roster, &id, &long, None, ChatType::Single)
            .unwrap()
            .name
            .chars()
            .count(),
        40
    );
}

#[test]
fn the_clone_gets_a_fresh_look_and_goes_last() {
    let temp = temp();
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    roster.create(vec![]);
    let (mascot, color) = roster.fresh_look();
    let copy = roster
        .clone_mono(temp.path(), None, &id, "Copy", None)
        .unwrap()
        .clone();
    assert_eq!((copy.mascot.clone(), copy.color), (mascot, color));
    assert_eq!(roster.monos.last().unwrap().id, copy.id);
    assert_eq!(roster.monos.len(), 4);
    assert!(roster.monos[..3]
        .iter()
        .all(|m| m.mascot != copy.mascot && m.color != copy.color));
}

#[test]
fn a_paused_heartbeat_keeps_its_minutes_but_is_not_scheduled() {
    let mut mono = Mono {
        heartbeat_minutes: 30,
        ..Default::default()
    };
    let state = heartbeat::State {
        last_run_at: 1,
        ..Default::default()
    };
    let now = 10 * 60 * 60_000;
    assert!(heartbeat::due(
        mono.heartbeat_scheduled_minutes(),
        &state,
        0,
        now
    ));
    mono.heartbeat_paused = true;
    assert_eq!(mono.heartbeat_minutes, 30);
    assert_eq!(mono.heartbeat_scheduled_minutes(), 0);
    assert!(!heartbeat::due(
        mono.heartbeat_scheduled_minutes(),
        &state,
        0,
        now
    ));
    let back: Mono = serde_json::from_str(&serde_json::to_string(&mono).unwrap()).unwrap();
    assert!(back.heartbeat_paused);
    let old: Mono = serde_json::from_str("{}").unwrap();
    assert!(!old.heartbeat_paused && old.chat_defaults.is_none());
}

#[test]
fn a_topic_note_with_an_odd_file_name_is_left_out_not_a_failure() {
    let temp = temp();
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    seed_files(temp.path(), &id);
    std::fs::write(
        temp.path().join(&id).join("memory").join("odd$name.md"),
        "x",
    )
    .unwrap();
    let copy = roster
        .clone_mono(temp.path(), None, &id, "Copy", None)
        .unwrap()
        .id
        .clone();
    let dir = temp.path().join(&copy).join("memory");
    assert!(dir.join("topic one.md").exists());
    assert!(!dir.join("odd$name.md").exists());
}

#[test]
fn a_clone_of_a_mono_without_heartbeat_stays_off_and_not_paused() {
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    roster.get_mut(&id).unwrap().heartbeat_minutes = 0;
    let copy = prepare(&roster, &id, "Copy", None, ChatType::Single).unwrap();
    assert_eq!(copy.heartbeat_minutes, 0);
    assert!(!copy.heartbeat_paused);
}

#[test]
fn paused_copy_switches_off_every_entry_also_unreadable_ones() {
    let text = r#"[
      {"id":"x","name":"Newer","instructions":"i","schedule":{"kind":"future"},
       "enabled":true,"runs":[{"at":1}],"runningSince":5,"runRequested":true,
       "fromCard":"c","lastRunAt":3,"lastOutcome":"posted","lastError":"e","nextRunAt":9}
    ]"#;
    let out = habits::paused_copy(Some(text)).unwrap().unwrap();
    let values: Vec<serde_json::Value> = serde_json::from_str(&out).unwrap();
    assert_eq!(values.len(), 1);
    let entry = values[0].as_object().unwrap();
    assert_eq!(entry["enabled"], false);
    assert_eq!(entry["id"], "x");
    for key in [
        "runs",
        "runningSince",
        "runRequested",
        "lastRunAt",
        "lastOutcome",
        "lastError",
        "nextRunAt",
    ] {
        assert!(!entry.contains_key(key), "{key}");
    }
}

#[test]
fn stored_defaults_read_the_saved_session_settings() {
    let temp = temp();
    let store = crate::store::Store::open(&temp.path().join("native.sqlite")).unwrap();
    let session = store.create("claude", "/tmp").unwrap();
    let settings = crate::agent::Settings {
        model: Some("m1".into()),
        effort: Some("high".into()),
        ..Default::default()
    };
    store
        .configure_agent(session.id, "claude", &settings)
        .unwrap();
    assert_eq!(
        stored_defaults(&store, session.id),
        Some(ChatDefaults {
            harness: Some("claude".into()),
            model: Some("m1".into()),
            effort: Some("high".into()),
            account: None,
            access: None,
        })
    );
    assert_eq!(stored_defaults(&store, 99_999), None);
}

#[test]
fn a_failed_rules_copy_rolls_the_clone_back() {
    let temp = temp();
    let path = temp.path().join("browser.sqlite");
    let conn = rusqlite::Connection::open(&path).unwrap();
    // A rules table without the columns the copy needs makes the copy fail.
    conn.execute_batch("CREATE TABLE mono_browser_rules(mono_id TEXT PRIMARY KEY, lines TEXT);")
        .unwrap();
    let store = MonoBrowserStore::at(path);
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    seed_files(temp.path(), &id);
    let before = roster.monos.len();
    let err = roster
        .clone_mono(temp.path(), Some(&store), &id, "Copy", None)
        .unwrap_err();
    assert!(err.contains("browser rules"), "{err}");
    assert_eq!(roster.monos.len(), before);
    assert_eq!(
        std::fs::read_dir(temp.path())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().is_dir())
            .count(),
        1
    );
}

#[test]
fn discard_removes_the_folder_and_the_rules_row() {
    let temp = temp();
    let store = browser_store(temp.path());
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    seed_files(temp.path(), &id);
    store.confirm_rules(&id, &["ask: x".to_string()]).unwrap();
    let clone = prepare(&roster, &id, "Copy", None, ChatType::Single).unwrap();
    copy_files(temp.path(), Some(&store), &id, &clone).unwrap();
    assert!(temp.path().join(&clone.id).is_dir());
    assert!(store.confirmed_rules(&clone.id).is_some());
    discard(temp.path(), Some(&store), &clone.id);
    assert!(!temp.path().join(&clone.id).exists());
    assert!(store.confirmed_rules(&clone.id).is_none());
    assert!(store.confirmed_rules(&id).is_some());
}

#[test]
fn add_clone_picks_the_look_at_add_time() {
    let mut roster = Roster::default();
    let id = busy_source(&mut roster);
    let clone = prepare(&roster, &id, "Copy", None, ChatType::Single).unwrap();
    roster.create(vec![]);
    let (mascot, color) = roster.fresh_look();
    assert_ne!(clone.mascot, mascot, "the prepared look is already taken");
    let added = roster.add_clone(clone);
    assert_eq!((added.mascot.clone(), added.color), (mascot, color));
}

#[test]
fn chat_defaults_load_without_an_access_and_keep_the_one_they_have() {
    // A roster saved before the access existed.
    let old: ChatDefaults =
        serde_json::from_str(r#"{"harness":"codex","model":"m","effort":"low","account":"a"}"#)
            .unwrap();
    assert_eq!(old.access, None);
    // A removed settings revision in an older file is ignored.
    let older: ChatDefaults = serde_json::from_str(r#"{"model":"m","rev":4}"#).unwrap();
    assert_eq!(older.model.as_deref(), Some("m"));
    let set = ChatDefaults {
        access: Some(crate::agent::AccessMode::ReadOnly),
        ..defaults()
    };
    let text = serde_json::to_string(&set).unwrap();
    assert!(text.contains(r#""access":"read-only""#), "{text}");
    assert_eq!(serde_json::from_str::<ChatDefaults>(&text).unwrap(), set);
    assert!(
        !serde_json::to_string(&defaults())
            .unwrap()
            .contains("access"),
        "an unset access is not written"
    );
}
