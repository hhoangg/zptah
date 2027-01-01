use super::*;
use habits::{Habit, Schedule};
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn identity_projects_order_and_hidden_sessions_survive_restart() {
    let temp = tempfile::tempdir().unwrap();
    let db = Store::open(&temp.path().join("native.sqlite")).unwrap();
    let mut roster = Roster::default();
    let a = roster
        .create(vec!["/one/app".into(), "/two/app".into()])
        .id
        .clone();
    let other = roster.create(vec!["/else".into()]).id.clone();
    let b = roster.create(vec!["/one/app".into()]).id.clone();
    assert!(roster.get(&a).unwrap().project(Some("app")).is_err());
    assert!(roster.get(&a).unwrap().project(Some("/outside")).is_err());
    assert!(roster.get(&a).unwrap().project(None).is_err());
    assert_eq!(roster.get(&b).unwrap().project(None).unwrap(), "/one/app");
    roster.reorder(&[b.clone(), a.clone()]);
    roster.hidden_sessions.push(17);
    roster.save(&db).unwrap();
    let saved = Roster::load(&db).unwrap();
    assert_eq!(
        saved.monos.iter().map(|m| &m.id).collect::<Vec<_>>(),
        vec![&b, &other, &a]
    );
    assert_eq!(saved.hidden_sessions, vec![17]);
    assert_ne!(saved.monos[0].mascot, saved.monos[1].mascot);
}
#[test]
fn memory_supersedes_uniquely_redacts_and_archives_before_prompt_budget() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let id = "memory-test";
    let secret = "sk-1234567890abcdefghijklmnop";
    let entry = memory::entry(&format!("Use Rust. token={secret}"), "2026-10-19", None).unwrap();
    assert!(!entry.contains(secret));
    let first = memory::add("# User notes\n", &entry);
    assert_eq!(memory::add(&first, &entry), first);
    let new = memory::entry("Use GPUI", "2026-10-19", None).unwrap();
    let replaced = memory::replace(&first, "Use Rust", Some(&new), "2026-10-19").unwrap();
    assert!(replaced.contains("~~"));
    assert!(memory::replace(&replaced, "not present", None, "2026-10-19").is_err());
    let mut many = "# User notes\nDo not drop this user-written line.\n".to_string();
    for n in 0..205 {
        many.push_str(&memory::entry(&format!("fact number {n}"), "2026-10-18", None).unwrap());
        many.push('\n');
    }
    memory::edit(root, id, None, |_| Ok(many.clone())).unwrap();
    let file = memory::read(root, id, None).unwrap().text.unwrap();
    assert!(file.lines().count() <= 200);
    assert!(file.contains("Do not drop"));
    assert!(file.contains("fact number 204"));
    assert!(files::read(root, id, None, "memory/archive.md")
        .unwrap()
        .text
        .unwrap()
        .contains("fact number 0"));
    assert_eq!(
        memory::search(root, id, "fact number 204", None)
            .unwrap()
            .len(),
        1
    );
    assert!(memory::topic("../secret").is_err());
}
#[test]
fn habit_updates_retry_conflicts_without_losing_other_edits() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let id = "habit-test";
    let now = 1_792_411_200_000;
    let a = Habit::new(
        "A".into(),
        "Report changes".into(),
        Schedule::default(),
        now,
    )
    .unwrap();
    let b = Habit::new("B".into(), "Check builds".into(), Schedule::default(), now).unwrap();
    let inject = AtomicBool::new(true);
    habits::update(root, id, |all| {
        if inject.swap(false, Ordering::SeqCst) {
            habits::update(root, id, |other| {
                other.push(b.clone());
                Ok(())
            })?;
        }
        all.push(a.clone());
        Ok(())
    })
    .unwrap();
    let all = habits::load(root, id).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id, b.id);
    assert_eq!(all[1].id, a.id);
    let mut h = a;
    h.enabled = false;
    h.next_run_at = now;
    assert!(!h.due(now));
    h.run_requested = true;
    assert!(h.due(now));
    h.running_since = Some(now);
    assert!(!h.due(now));
    assert!(habits::report("`NOTHING_TO_REPORT`").is_none());
    assert!(habits::report("The build failed.\nNOTHING_TO_REPORT")
        .unwrap()
        .contains("build failed"));
}
#[test]
fn schedules_are_strictly_future_and_reject_invalid_fields() {
    let now = 1_792_411_200_000;
    for kind in ["hourly", "daily", "weekdays", "weekly"] {
        let s = Schedule {
            schedule_kind: kind.into(),
            ..Default::default()
        };
        let next = s.next(now).unwrap();
        assert!(next > now);
        assert!(next - now <= 8 * 86400000);
        assert!(s.next(next).unwrap() > next);
    }
    assert!(Schedule {
        time: "25:00".into(),
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(Schedule {
        minute: 60,
        ..Default::default()
    }
    .validate()
    .is_err());
    let s: Schedule = serde_json::from_str(r#"{"kind":"hourly","minute":15}"#).unwrap();
    assert_eq!(s.minute, 15);
}
#[test]
fn delivery_receipt_is_saved_with_the_user_message() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("native.sqlite");
    let mut db = Store::open(&path).unwrap();
    let session = db.create("codex", "/project").unwrap();
    let row = Row {
        role: "user".into(),
        text: "hello".into(),
        first: true,
        sent_at: None,
    };
    db.write_rows_with_message(session.id, 0, std::slice::from_ref(&row), Some("message-1"))
        .unwrap();
    drop(db);
    let db = Store::open(&path).unwrap();
    assert_eq!(db.load(session.id).unwrap().rows, vec![row]);
    assert_eq!(
        db.setting(&format!("mono-delivered:{}:message-1", session.id))
            .unwrap()
            .as_deref(),
        Some("1")
    );
}
#[test]
fn a_launch_saved_before_completion_delivery_loads_as_group() {
    let old = r#"{"sessionId":7,"cwd":"/p","title":"t","harness":"codex","model":null,"originTurn":4294967297,"notifyOnComplete":true}"#;
    let launch: Launch = serde_json::from_str(old).unwrap();
    assert!(!launch.each);
    let saved = serde_json::to_value(Launch {
        each: true,
        ..launch
    })
    .unwrap();
    assert_eq!(saved["each"], true);
}
#[test]
fn a_launch_is_shown_only_when_a_workflow_run_made_it() {
    let old = r#"{"sessionId":7,"cwd":"/p","title":"t","harness":"codex","model":null,"originTurn":4294967297,"notifyOnComplete":true}"#;
    let launch: Launch = serde_json::from_str(old).unwrap();
    assert!(!launch.visible);
    // The flag is only written when set, so saved Monos keep their shape.
    assert!(serde_json::to_value(&launch)
        .unwrap()
        .get("visible")
        .is_none());
    let shown = serde_json::to_value(Launch {
        visible: true,
        ..launch
    })
    .unwrap();
    assert_eq!(shown["visible"], true);
    assert!(serde_json::from_value::<Launch>(shown).unwrap().visible);
}
#[test]
fn the_prompt_and_help_describe_each_delivery_and_habit_reporting() {
    let mut roster = Roster::default();
    let mono = roster.create(vec!["/p".into()]).clone();
    let files = files::AgentFiles {
        id: mono.id.clone(),
        dir: String::new(),
        soul: None,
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
    let context = context(&mono, &files, std::path::Path::new("/bin/app"), false, None);
    for needle in [
        "completionDelivery",
        "\"each\"",
        "habit run",
        "not to the run",
        "parentSessionId",
        "folderName",
    ] {
        assert!(context.contains(needle), "context lacks {needle}");
    }
    assert!(!context.contains("app-<"), "Tauri id scheme leaked");
    for needle in [
        "\"each\" delivers",
        "habit run",
        "report to the Mono's chat",
        "draft:true with notifyOnComplete:true is refused",
        "sessions.start notifyOnComplete defaults to true",
        "sessions.send notifyOnComplete defaults to false",
    ] {
        assert!(bridge::HELP.contains(needle), "help lacks {needle}");
    }
    assert!(!bridge::HELP.contains("Ignored for drafts"));
    for needle in [
        "accounts.list {provider?}",
        "target?,account?,goal?,goalMaxTurns?}",
        "sessions.start account:",
        "NEW codespace or sandbox only",
        "the account belongs to the instance",
    ] {
        assert!(bridge::HELP.contains(needle), "help lacks {needle}");
    }
    for needle in [
        "model, effort and account",
        "@provider/label",
        "local sessions only",
    ] {
        assert!(context.contains(needle), "context lacks {needle}");
    }
}
#[test]
fn the_prompt_and_help_describe_workflows() {
    let mut roster = Roster::default();
    let mono = roster.create(vec!["/p".into()]).clone();
    let files = files::AgentFiles {
        id: mono.id.clone(),
        dir: String::new(),
        soul: None,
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
    let context = context(&mono, &files, std::path::Path::new("/bin/app"), false, None);
    for needle in [
        "workflows.guide",
        "workflows.validate",
        "workflows.resumeRun",
        "{{nodeId.field}}",
        "{{run.round}}",
        "A project is one of the app's projects: name it with a project input ({{inputs.X}}, preferred, so the workflow can be shared and exported) or by the path or name the app lists it under",
        "add or change one when the work calls for it, and tell the user what it does",
        "only then save it with workflows.add or workflows.update",
        "A workflow you add is saved enabled and runs on its own, each run logged in Workflows; one with issues is saved paused until you fix them",
        "Changing what an existing workflow does keeps it enabled and needs no new review",
        "workflows.run needs the workflow to be resumed (not paused)",
        "its model is written `<harness>:<id from models.list>`, for Claude without the `claude-` prefix (for example claude:sonnet-5, as in workflows.guide)",
        "workflows.validate flags one it does not",
    ] {
        assert!(context.contains(needle), "context lacks {needle}");
    }
    // The help of monos.send says the switch is on by default, as `Mono::default()` has it.
    assert!(bridge::HELP.contains("turned on in its settings (on by default)"));
    assert!(!bridge::HELP.contains("(off by default)"));
    // Habit runs, heartbeats and workflow questions are refused for monos.send, and the help says so.
    assert!(bridge::HELP.contains("can call monos.list but not monos.send"));
    assert!(!bridge::HELP.contains("workflow questions follow the sessions.* rules"));
    // The paragraph follows the habits and keeps the native CLI's words (no React `app ` prefix).
    assert!(
        context.find("Habits are scheduled work").unwrap()
            < context.find("Workflows are graphs of steps").unwrap()
    );
    // A project may be a path or a name of the app's projects, not only an input (F11).
    assert!(!context.contains("Projects are always inputs, never paths"));
    assert!(!context.contains("`app workflows"));
    assert!(!context.contains("workflows_rules"));
    for action in [
        "list",
        "get",
        "add",
        "validate",
        "guide",
        "update",
        "setInputs",
        "run",
        "stop",
        "pause",
        "resume",
        "resumeRun",
        "remove",
        "export",
        "import",
        "runs",
    ] {
        let name = format!("workflows.{action}");
        assert!(
            bridge::HELP.contains(&format!("{name} {{")),
            "help lacks {name}"
        );
        assert!(
            api::validate(&name, &serde_json::json!({})).is_ok(),
            "{name} is not an app action"
        );
    }
    for name in ["monos.list", "monos.send"] {
        assert!(
            bridge::HELP.contains(&format!("{name} {{")),
            "help lacks {name}"
        );
    }
    assert!(api::validate("monos.list", &serde_json::json!({})).is_ok());
    assert!(api::validate(
        "monos.send",
        &serde_json::json!({"mono":"b","message":"m","notifyOnReply":false})
    )
    .is_ok());
    assert!(api::validate("monos.send", &serde_json::json!({"notifyOnReply":"yes"})).is_err());
    assert!(
        crate::mono::instructions(&crate::mono::Mono::default(), std::path::Path::new("/x"))
            .contains("## Other Monos")
    );
    for needle in [
        "saved enabled and runs on its own",
        "needing review",
        "returns at once",
        "<harness>:<id from models.list>\", for Claude without the \"claude-\" prefix, for example \"claude:sonnet-5\" as in workflows.guide",
        "workflows.validate flags an effort the model does not offer",
        "limit 1 to 20, default 5",
    ] {
        assert!(bridge::HELP.contains(needle), "help lacks {needle}");
    }
}

#[test]
fn context_shows_how_to_delegate_without_running_help() {
    let mono = Mono {
        projects: vec!["/repo".into()],
        ..Default::default()
    };
    let files = files::AgentFiles {
        id: mono.id.clone(),
        dir: String::new(),
        soul: Some(DEFAULT_SOUL.into()),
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
    let executable = std::path::Path::new("/Applications/zptah.app/monocode");
    let start = r#"/Applications/zptah.app/monocode app sessions.start --json '{"project":"<assigned path>","title":"<short title>","prompt":"<complete instructions>","notifyOnComplete":true}'"#;
    let rules = instructions(&mono, executable);
    assert!(rules.contains(start));
    assert!(rules.contains("## Be quick"));
    assert!(rules.contains("- /repo"));
    // Without system instructions, the rules ride along in the message.
    let inline = context(&mono, &files, executable, false, None);
    assert!(inline.contains(&rules));
    assert!(inline.contains("<soul>"));
    // With them, the message carries only what changes between turns.
    let system = context(&mono, &files, executable, true, None);
    assert!(!system.contains(start));
    assert!(system.contains("<soul>") && system.contains("<memory>"));
    assert!(system_instructions_supported(crate::provider::Kind::Claude));
    assert!(system_instructions_supported(crate::provider::Kind::Codex));
    assert!(!system_instructions_supported(crate::provider::Kind::Devin));
}

#[test]
fn a_resumed_conversation_gets_rules_it_has_not_seen_in_the_message() {
    use crate::provider::Kind;
    // A fresh thread takes them as developer instructions.
    assert!(rules_in_system(Kind::Codex, false, None, "new"));
    // Codex keeps a thread's first instructions, so a moved app CLI or
    // rules from before they lived there must come with the message.
    assert!(!rules_in_system(Kind::Codex, true, None, "new"));
    assert!(!rules_in_system(Kind::Codex, true, Some("old"), "new"));
    assert!(rules_in_system(Kind::Codex, true, Some("new"), "new"));
    // Claude Code sends the system prompt of the first request again on every resume.
    assert!(rules_in_system(Kind::Claude, false, None, "new"));
    assert!(!rules_in_system(Kind::Claude, true, Some("old"), "new"));
    assert!(rules_in_system(Kind::Claude, true, Some("new"), "new"));
    // A receipt from before this was known claims rules that never arrived.
    let (rules, old) = ("rules", files::content_hash("rules"));
    let now = rules_receipt(Kind::Claude, rules);
    assert!(!rules_in_system(Kind::Claude, true, Some(&old), &now));
    assert_eq!(rules_receipt(Kind::Codex, rules), old);
    assert!(!rules_in_system(Kind::Devin, false, None, "new"));
}

#[test]
fn subsessions_fill_only_a_start_that_names_no_model() {
    let set = Subsessions {
        harness: Some("claude".into()),
        model: Some("opus".into()),
        effort: Some("high".into()),
        account: None,
    };
    let mut bare = serde_json::json!({"prompt": "x"});
    set.fill(&mut bare, "codex");
    assert_eq!(
        bare,
        serde_json::json!({"prompt": "x", "harness": "claude", "model": "opus", "effort": "high"})
    );
    for chosen in ["harness", "model", "modelSettings", "effort"] {
        let mut named = serde_json::json!({"prompt": "x", chosen: "codex"});
        let before = named.clone();
        set.fill(&mut named, "codex");
        assert_eq!(named, before, "{chosen} is the agent's own choice");
    }
    let effort_only = Subsessions {
        effort: Some("low".into()),
        ..Default::default()
    };
    let mut input = serde_json::json!({"prompt": "x"});
    effort_only.fill(&mut input, "codex");
    assert_eq!(input, serde_json::json!({"prompt": "x", "effort": "low"}));
}

#[test]
fn old_subsessions_data_reads_back_unchanged_and_writes_no_account() {
    // Saved before the account existed: it deserializes, and serializes the same.
    let old = serde_json::json!({"harness": "claude", "model": "opus", "effort": null});
    let set: Subsessions = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(set.account, None);
    assert_eq!(serde_json::to_value(&set).unwrap()["harness"], "claude");
    assert!(serde_json::to_value(&set).unwrap().get("account").is_none());
    let empty: Subsessions = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(empty, Subsessions::default());
    // A whole Mono saved without `subsessions` keeps its defaults.
    let mono: Mono = serde_json::from_value(serde_json::json!({"id": "m1"})).unwrap();
    assert_eq!(mono.subsessions, None);
    // The account round trips by id.
    let with = Subsessions {
        account: Some("acct-1".into()),
        ..Default::default()
    };
    let back: Subsessions = serde_json::from_str(&serde_json::to_string(&with).unwrap()).unwrap();
    assert_eq!(back.account.as_deref(), Some("acct-1"));
    // An account alone (the Mono's own provider) is a real setting, not "inherit everything".
    assert_eq!(with.clone().normalized(), Some(with));
    let blank = Subsessions {
        account: Some("  ".into()),
        ..Default::default()
    };
    assert_eq!(blank.normalized(), None);
}

#[test]
fn subsessions_default_account_fills_only_for_the_provider_it_was_set_for() {
    let set = Subsessions {
        harness: Some("claude".into()),
        model: Some("opus".into()),
        effort: None,
        account: Some("work".into()),
    };
    // Mono on codex, sessions on claude: a bare start takes the other provider and its account.
    let mut bare = serde_json::json!({"prompt": "x"});
    set.fill(&mut bare, "codex");
    assert_eq!(
        bare,
        serde_json::json!({"prompt": "x", "harness": "claude", "model": "opus", "account": "work"})
    );
    // An explicit account wins.
    let mut named = serde_json::json!({"prompt": "x", "account": "home"});
    set.fill(&mut named, "codex");
    assert_eq!(named["account"], "home");
    assert_eq!(named["harness"], "claude");
    // An explicit harness of another provider never gets this provider's account.
    let mut other = serde_json::json!({"prompt": "x", "harness": "codex"});
    set.fill(&mut other, "codex");
    assert_eq!(
        other,
        serde_json::json!({"prompt": "x", "harness": "codex"})
    );
    // The same provider with only a model named keeps its account.
    let mut same = serde_json::json!({"prompt": "x", "harness": "claude", "model": "sonnet"});
    set.fill(&mut same, "codex");
    assert_eq!(same["account"], "work");
    assert_eq!(same["model"], "sonnet");
    // A cloud target keeps its own account rules.
    let mut cloud = serde_json::json!({"prompt": "x", "target": {"kind": "codespace"}});
    set.fill(&mut cloud, "codex");
    assert!(cloud.get("account").is_none());
    // Provider inherited: an account alone applies to the Mono's own provider only.
    let own = Subsessions {
        account: Some("work".into()),
        ..Default::default()
    };
    let mut bare = serde_json::json!({"prompt": "x"});
    own.fill(&mut bare, "claude");
    assert_eq!(bare, serde_json::json!({"prompt": "x", "account": "work"}));
    let mut elsewhere = serde_json::json!({"prompt": "x", "harness": "codex"});
    own.fill(&mut elsewhere, "claude");
    assert!(elsewhere.get("account").is_none());
    let mut model_only = serde_json::json!({"prompt": "x", "model": "opus"});
    own.fill(&mut model_only, "claude");
    assert_eq!(model_only["account"], "work");
}

#[test]
fn subsessions_account_resets_when_the_provider_changes_and_effort_follows_the_model() {
    let mut set = Subsessions {
        harness: Some("claude".into()),
        model: Some("opus".into()),
        effort: Some("high".into()),
        account: Some("work".into()),
    };
    // Same provider and model: nothing resets.
    set.pick_model("codex", "claude", Some("opus".into()));
    assert_eq!(set.account.as_deref(), Some("work"));
    assert_eq!(set.effort.as_deref(), Some("high"));
    // Same provider, another model: the effort may not fit, the account does.
    set.pick_model("codex", "claude", Some("sonnet".into()));
    assert_eq!(set.account.as_deref(), Some("work"));
    assert_eq!(set.effort, None);
    // Another provider: the account goes back to that provider's default.
    set.effort = Some("low".into());
    set.pick_model("codex", "codex", Some("gpt".into()));
    assert_eq!(set.account, None);
    assert_eq!(set.effort, None);
    assert_eq!(set.harness.as_deref(), Some("codex"));
    // An account picked for codex survives a model change within codex.
    set.account = Some("pro".into());
    set.pick_model("claude", "codex", None);
    assert_eq!(set.account.as_deref(), Some("pro"));
    // Back to inheriting: a codex account does not apply to a claude Mono.
    set.inherit_model("claude");
    assert_eq!(set, Subsessions::default());
    // Inheriting keeps an account of the Mono's own provider.
    let mut own = Subsessions {
        harness: Some("claude".into()),
        model: Some("opus".into()),
        effort: None,
        account: Some("work".into()),
    };
    own.inherit_model("claude");
    assert_eq!(own.account.as_deref(), Some("work"));
    assert_eq!(own.harness, None);
    // The Mono moving to another provider drops an account that followed the old one,
    // but not one of an explicitly chosen provider.
    own.follow_own_provider("claude", "codex");
    assert_eq!(own.account, None);
    let mut chosen = Subsessions {
        harness: Some("claude".into()),
        account: Some("work".into()),
        ..Default::default()
    };
    chosen.follow_own_provider("claude", "codex");
    assert_eq!(chosen.account.as_deref(), Some("work"));
}

#[test]
fn subsessions_normalize_away_when_everything_is_inherited() {
    assert_eq!(Subsessions::default().normalized(), None);
    let blank = Subsessions {
        harness: Some(" ".into()),
        ..Default::default()
    };
    assert_eq!(blank.normalized(), None);
    // A model without its provider can't be named.
    let orphan = Subsessions {
        model: Some("opus".into()),
        ..Default::default()
    };
    assert_eq!(orphan.normalized(), None);
}

#[test]
fn rules_live_in_instructions_and_the_context_only_repeats_them_when_not_in_system() {
    let mut roster = Roster::default();
    let mono = roster.create(vec!["/p".into()]).clone();
    let files = files::AgentFiles {
        id: mono.id.clone(),
        dir: String::new(),
        soul: None,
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
    let path = std::path::Path::new("/bin/app");
    let rules = instructions(&mono, path);
    for needle in [
        "completionDelivery",
        "parentSessionId",
        "folderName",
        "Workflows are graphs of steps",
        "workflows.guide",
        "zptah",
    ] {
        assert!(rules.contains(needle), "instructions lack {needle}");
    }
    // Rules held by the system instructions are not repeated in the message.
    let slim = context(&mono, &files, path, true, None);
    for absent in [
        "Workflows are graphs of steps",
        "workflows.guide",
        "completionDelivery",
    ] {
        assert!(!slim.contains(absent), "context repeats {absent}");
    }
    for needle in ["<soul>", "<memory>", "zptah adds this context"] {
        assert!(slim.contains(needle), "context lacks {needle}");
    }
    // Without system instructions the same rules travel in the message.
    let full = context(&mono, &files, path, false, None);
    assert!(full.contains("Workflows are graphs of steps"));
    assert!(full.contains("completionDelivery"));
}

#[test]
fn app_update_is_documented_validated_and_captioned() {
    use serde_json::json;
    assert!(bridge::HELP.contains("app.update {mode?:"));
    assert!(bridge::HELP.contains("never a downgrade"));
    assert!(bridge::HELP.contains("confirmation_required"));
    assert_eq!(
        crate::tool::app_activity("app.update", false),
        ("Updated", "the app")
    );
    for input in [json!({}), json!({"mode": "check"})] {
        assert_eq!(api::validate("app.update", &input), Ok(()), "{input}");
    }
    // No version and no URL can be named: the feed alone decides.
    for input in [
        json!({"mode": "downgrade"}),
        json!({"mode": "install", "force": true}),
        json!({"mode": "install", "confirm": true}),
        json!({"mode": "install", "version": "0.0.1"}),
        json!({"url": "https://example.test/app.zip"}),
    ] {
        assert!(api::validate("app.update", &input).is_err(), "{input}");
    }
    // Not an Operator action: only a Mono may update the app.
    assert!(crate::app_access::validate_operator("app.update", &json!({})).is_err());
}

#[test]
fn terminal_actions_are_documented_validated_and_captioned() {
    use serde_json::json;
    for action in [
        "terminals.list",
        "terminals.open",
        "terminals.send",
        "terminals.read",
        "terminals.stop",
        "terminals.close",
        "terminals.layout",
    ] {
        assert!(
            bridge::HELP.contains(&format!("{action} {{")),
            "help lacks {action}"
        );
        assert!(
            crate::tool::app_activity(action, false).1 != "the app",
            "{action} has no caption"
        );
    }
    assert!(bridge::HELP.contains("use key for control keys"));
    assert!(!bridge::HELP.contains("Allow it for you"));
    assert!(!bridge::HELP.contains("The user declined this command"));
    assert!(bridge::HELP.contains("place:\"dock\"|\"tab\"|\"split\""));
    assert!(bridge::HELP.contains("may only call terminals.list and terminals.read"));
    for (action, input) in [
        ("terminals.list", json!({"project": "/p"})),
        (
            "terminals.open",
            json!({"label": "BE", "action": "a1", "place": "split", "beside": "t-1", "direction": "down", "reveal": true, "cwd": "src", "project": "/p"}),
        ),
        ("terminals.open", json!({"label": "BE", "place": "tab"})),
        ("terminals.open", json!({"label": "BE", "place": "dock"})),
        ("terminals.send", json!({"id": "t-1", "key": "ctrl-c"})),
        ("terminals.read", json!({"id": "t-1", "lines": 50})),
        ("terminals.stop", json!({"id": "t-1"})),
        ("terminals.close", json!({"id": "t-1"})),
        (
            "terminals.layout",
            json!({"preset": "columns", "ids": ["t-1", "t-2"], "reveal": false, "project": "/p"}),
        ),
    ] {
        assert_eq!(api::validate(action, &input), Ok(()), "{action}");
    }
    assert!(api::validate("terminals.read", &json!({"id": "t-1", "lines": "many"})).is_err());
    assert!(api::validate("terminals.open", &json!({"label": "BE", "reveal": "yes"})).is_err());
    assert!(api::validate("terminals.send", &json!({"id": "t-1", "bogus": 1})).is_err());
    assert_eq!(
        crate::tool::app_activity("terminals.layout", false),
        ("Arranged", "terminals")
    );
    let layout = |input| api::validate("terminals.layout", &input);
    assert!(layout(json!({"preset": "grid"})).is_err());
    assert!(layout(json!({"preset": "stack", "ids": ["t-1"]})).is_err());
    assert!(layout(json!({"preset": "rows", "ids": []})).is_err());
    assert!(layout(json!({"preset": "rows", "ids": [1]})).is_err());
    assert!(layout(json!({"preset": "rows", "ids": ["t-1", "t-1"]})).is_err());
    let seven: Vec<_> = (1..=7).map(|n| format!("t-{n}")).collect();
    assert!(layout(json!({"preset": "grid", "ids": seven})).is_err());
    assert!(layout(json!({"preset": "grid", "ids": ["t-1"], "bogus": 1})).is_err());
    // Not an Operator action: only a Mono drives terminals.
    assert!(crate::app_access::validate_operator("terminals.list", &json!({})).is_err());
    let rules = instructions(&Mono::default(), std::path::Path::new("/bin/app"));
    assert!(rules.contains("terminals.open") && rules.contains("agent CLI"));
    // Free input has no approval; the scope rule and where it can be placed are said.
    assert!(rules.contains("with no approval"));
    assert!(rules.contains("inside the project or one of its git worktrees"));
    assert!(rules.contains("place \"dock\""));
    assert!(!rules.contains("Allow this command"));
}

#[test]
fn terminal_input_is_capped() {
    use serde_json::json;
    let big = "x".repeat(api::TERMINAL_INPUT_MAX + 1);
    let fits = "x".repeat(api::TERMINAL_INPUT_MAX);
    for (action, field, base) in [
        ("terminals.send", "text", json!({"id": "t-1"})),
        ("terminals.open", "command", json!({"label": "BE"})),
    ] {
        let mut ok = base.clone();
        ok[field] = json!(fits);
        assert_eq!(api::validate(action, &ok), Ok(()), "{field}");
        let mut bad = base;
        bad[field] = json!(big);
        assert!(api::validate(action, &bad).unwrap_err().contains("4096"));
    }
}

#[test]
fn a_roster_saved_with_a_terminal_allow_list_still_loads_and_drops_it() {
    let old: Mono = serde_json::from_str(
        r#"{"id":"a","name":"N","terminalAllow":["v2\u001f/work/app\u001fcommand\u001fnpm test"]}"#,
    )
    .unwrap();
    assert_eq!((old.id.as_str(), old.name.as_str()), ("a", "N"));
    assert!(!serde_json::to_string(&old)
        .unwrap()
        .contains("terminalAllow"));
}

#[test]
fn redact_masks_a_private_key_whose_end_is_missing_to_the_end_of_the_text() {
    use super::memory::redact;
    let body = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASC";
    // A complete block is masked on its own and the text around it stays.
    let whole = redact(&format!(
        "before\n-----BEGIN PRIVATE KEY-----\n{body}\n-----END PRIVATE KEY-----\nafter"
    ));
    assert!(whole.starts_with("before\n") && whole.ends_with("\nafter"));
    assert!(!whole.contains(body));
    // A block cut off by a window or a cap is a secret to the end.
    let cut = redact(&format!(
        "before\n-----BEGIN OPENSSH PRIVATE KEY-----\n{body}\nmore secret lines"
    ));
    assert!(cut.starts_with("before\n") && cut.contains("redacted"));
    assert!(!cut.contains(body) && !cut.contains("more secret"));
    // Only the start of a block is in the text: nothing of it is left readable.
    let start = redact("-----BEGIN RSA PRIVATE KEY-----");
    assert!(!start.contains("BEGIN") && start.contains("redacted"));
    // Ordinary text is untouched.
    assert_eq!(redact("no secrets here"), "no secrets here");
}

#[test]
fn redact_output_masks_named_secrets_vendor_tokens_and_url_passwords() {
    use super::memory::redact_output as redact;
    let masked = |text: &str, secret: &str| {
        let out = redact(text);
        assert!(!out.contains(secret), "{secret} survived in {out}");
        assert!(out.contains("redacted"), "{out}");
        out
    };
    masked("DB_PASSWORD=hunter2", "hunter2");
    masked("export NPM_TOKEN=abc123xyz", "abc123xyz");
    masked("AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI", "wJalrXUtnFEMI");
    masked("{\"password\": \"s3cret-value\"}", "s3cret-value");
    masked("api_key: topsecretvalue", "topsecretvalue");
    masked("client_secret = abcdef", "abcdef");
    // Vendor tokens, built so no realistic token sits in this source.
    let stripe = concat!("sk_", "live_", "4eC39HqLyjWDarjtT1zdp7dc");
    masked(&format!("key {stripe} here"), stripe);
    masked(
        &format!("sk_{}_{}", "test", "51HabcDEFghiJKLmno"),
        "51HabcDEF",
    );
    let google = format!("{}{}", "AIza", "SyA".to_owned() + &"b".repeat(32));
    masked(&format!("g {google}"), &google);
    let npm = format!("{}{}", "npm_", "a".repeat(36));
    masked(&format!("//registry:_authToken={npm}"), &npm);
    masked(&format!("x {npm} y"), &npm);
    let github = format!("{}{}", "ghp_", "A".repeat(36));
    masked(&format!("token {github}"), &github);
    // Only the password of an address is masked; the address stays readable.
    let url = masked("postgres://admin:pa55w0rd@db.internal:5432/app", "pa55w0rd");
    assert!(url.starts_with("postgres://admin:") && url.ends_with("@db.internal:5432/app"));
    assert_eq!(
        redact("see https://example.com:8080/path and user@host"),
        "see https://example.com:8080/path and user@host"
    );
    // A value one vendor pattern also knows is masked once, whole.
    let twice = redact(&format!("NPM_TOKEN={npm}"));
    assert_eq!(twice.matches("redacted").count(), 1, "{twice}");
    assert!(
        twice.ends_with("chars»") && !twice.contains("chars» "),
        "{twice}"
    );
    // A key's header is not eaten by a name in front of it.
    let key =
        redact("API_KEY=-----BEGIN PRIVATE KEY-----\nMIIEvQIBADAN\n-----END PRIVATE KEY-----");
    assert!(!key.contains("MIIEvQ"), "{key}");
}

#[test]
fn prose_that_only_mentions_a_secret_word_is_not_masked() {
    use super::memory::{redact, redact_output};
    for text in [
        "max_tokens: 8192",
        "Design tokens: colors and spacing",
        "secretary: Bob",
        "passwords: rotate monthly",
        "tokenizer = bpe",
    ] {
        assert_eq!(redact(text), text);
        assert_eq!(redact_output(text), text, "terminal output keeps {text}");
    }
    // A name that ends in the word is masked in output, with or without a quote.
    for text in ["db_password=x1", "\"api_key\": \"abc\"", "NPM_TOKEN: t0k"] {
        assert!(redact_output(text).contains("redacted"), "{text}");
    }
    // Memory keeps its old, narrow rule: the word on its own, and vendor tokens.
    assert!(redact("password: hunter2").contains("redacted"));
    assert_eq!(redact("DB_PASSWORD=hunter2"), "DB_PASSWORD=hunter2");
    assert!(redact("sk-abcdefghijklmnopqrstuv").contains("redacted"));
    assert_eq!(redact("postgres://a:pw@h/db"), "postgres://a:pw@h/db");
}

#[test]
fn a_monos_rules_ask_for_absolute_paths_outside_its_projects() {
    let rules = instructions(&Mono::default(), std::path::Path::new("/bin/app"));
    assert!(rules.contains(crate::files::links::MENTION_RULE), "{rules}");
    assert!(rules.contains("absolute path if it lies outside the project"));
}

#[test]
fn a_mono_without_a_badge_wears_its_mascots_emoji_and_the_field_is_not_saved() {
    let mono = Mono {
        mascot: "frog".into(),
        ..Mono::default()
    };
    assert_eq!(mono.badge(), "\u{1F438}");
    let json = serde_json::to_value(&mono).unwrap();
    assert!(json.get("badgeEmoji").is_none(), "{json}");
    // An old roster has no field and loads with the mascot's emoji.
    let old: Mono = serde_json::from_str(r#"{"id":"abc","mascot":"ghost"}"#).unwrap();
    assert_eq!(old.badge_emoji, None);
    assert_eq!(old.badge(), "\u{1F47B}");
    for (mascot, emoji) in [
        ("invader", "\u{1F47E}"),
        ("ghost", "\u{1F47B}"),
        ("robot", "\u{1F916}"),
        ("cat", "\u{1F431}"),
        ("skull", "\u{1F480}"),
        ("crab", "\u{1F980}"),
        ("mushroom", "\u{1F344}"),
        ("rocket", "\u{1F680}"),
        ("dino", "\u{1F996}"),
        ("frog", "\u{1F438}"),
    ] {
        assert_eq!(project_appearance::mascot_emoji(mascot), emoji, "{mascot}");
    }
}

#[test]
fn a_badge_is_one_emoji_and_survives_a_round_trip() {
    let mut mono = Mono {
        badge_emoji: Some("  \u{1F984} ".into()),
        ..Mono::default()
    };
    mono.normalize();
    assert_eq!(mono.badge_emoji.as_deref(), Some("\u{1F984}"));
    assert_eq!(mono.badge(), "\u{1F984}");
    let json = serde_json::to_string(&mono).unwrap();
    assert!(json.contains("\"badgeEmoji\""), "{json}");
    let back: Mono = serde_json::from_str(&json).unwrap();
    assert_eq!(back.badge_emoji.as_deref(), Some("\u{1F984}"));
}

#[test]
fn text_that_is_not_one_emoji_is_not_a_badge() {
    use project_appearance::clean_badge_emoji;
    for ok in [
        "\u{1F438}",
        "\u{2764}\u{FE0F}",
        "\u{1F44D}\u{1F3FD}",
        "\u{1F1FB}\u{1F1F3}",
        "1\u{FE0F}\u{20E3}",
        "\u{1F469}\u{200D}\u{1F4BB}",
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        "\u{2B50}",
        "\u{2B06}\u{FE0F}",
    ] {
        assert_eq!(clean_badge_emoji(ok).as_deref(), Some(ok), "{ok:?}");
    }
    for bad in [
        "",
        "   ",
        "a",
        "ab",
        "7",
        "\u{1F438}\u{1F431}",
        "\u{1F438}x",
        "\u{1F469}\u{200D}",
        "\u{1F1FB}",
        "hello",
        "\u{2192}",
        "\u{2B06}",
        "\u{2B1D}",
        "\u{1F3FD}",
        "\u{1F438}\u{1F431}\u{1F436}\u{1F98A}\u{1F43C}\u{1F984}\u{1F419}\u{1F989}\u{1F41D}",
    ] {
        assert_eq!(clean_badge_emoji(bad), None, "{bad:?}");
    }
    let mut mono = Mono {
        badge_emoji: Some("not an emoji".into()),
        ..Mono::default()
    };
    mono.normalize();
    assert_eq!(mono.badge_emoji, None, "falls back to the mascot");
}

#[test]
fn a_monos_rules_name_the_chief_only_while_it_is_on() {
    let mut mono = Mono::default();
    let off = instructions(&mono, std::path::Path::new("/bin/app"));
    assert!(!off.contains("Commands from the owner via the Chief"));
    mono.chief_rules = true;
    let on = instructions(&mono, std::path::Path::new("/bin/app"));
    assert!(on.contains("Commands from the owner via the Chief"));
    assert_ne!(
        files::content_hash(&off),
        files::content_hash(&on),
        "the rules hash changes with the toggle"
    );
}
#[test]
fn the_rules_carry_the_dot_section_last_and_the_choice_is_saved() {
    let exe = std::path::Path::new("/bin/app");
    let mut mono = Mono::default();
    assert!(!instructions(&mono, exe).contains("## Dot"));
    assert!(!serde_json::to_string(&mono).unwrap().contains("\"dot\""));
    mono.dot_rules = Some("## Dot\nThe user's soul wins over this section.".into());
    mono.dot = Some("d2".into());
    assert!(instructions(&mono, exe).ends_with("soul wins over this section."));
    let saved = serde_json::to_string(&mono).unwrap();
    assert!(!saved.contains("## Dot"), "built again each time");
    let back: Mono = serde_json::from_str(&saved).unwrap();
    assert_eq!((back.dot.as_deref(), back.dot_rules), (Some("d2"), None));
}
#[test]
fn the_help_and_the_rules_guide_monos_to_give_delegated_work_a_goal() {
    let rules = instructions(&Mono::default(), std::path::Path::new("/bin/app"));
    // The rules: a goal for multi-step work, none for quick lookups, Claude only, bounded.
    for needle in [
        "## Goals",
        "PR opened, CI green",
        "no sandbox of mine left in sbx --cloud ls",
        "Do not pass a goal for a quick lookup",
        "only for Claude sessions",
        "goalMaxTurns",
    ] {
        assert!(rules.contains(needle), "the rules lack {needle}");
    }
    // The help: the inputs, the Claude-only refusal, the limit and the fields it reports.
    for needle in [
        "goal?,goalMaxTurns?}",
        "sessions.start goal:",
        "Do not pass one for a quick lookup",
        "goal is only supported for Claude sessions",
        "(1 to 500, default 200",
        "goalStatus",
        "goalReason",
        "[Goal met: ...]",
    ] {
        assert!(bridge::HELP.contains(needle), "the help lacks {needle}");
    }
    // The tool description a Mono reads carries the help.
    let tools = bridge::tool_definitions_for(false);
    assert!(tools[0]["description"]
        .as_str()
        .is_some_and(|d| d.contains("sessions.start goal:")));
}

#[test]
fn the_rules_and_help_say_when_to_answer_a_session_and_when_to_ask() {
    let mut roster = Roster::default();
    let mono = roster.create(vec!["/p".into()]).clone();
    let rules = instructions(&mono, std::path::Path::new("/bin/app"));
    assert!(rules.contains(needs_input::RULE));
    assert!(bridge::HELP.contains(needs_input::RULE));
    assert!(bridge::HELP.contains("sessions.answer {sessionId"));
    assert!(bridge::HELP.contains("waitingForInput"));
    for needle in [
        "sessions.answer",
        "money",
        "a rule the user gave you",
        "always:true",
        "recommended option",
        "Ask the user",
    ] {
        assert!(needs_input::RULE.contains(needle), "rule lacks {needle}");
    }
}

#[test]
fn the_checkpoint_tools_are_app_actions_with_their_own_inputs() {
    for name in ["checkpoint.read", "checkpoint.write"] {
        assert!(
            bridge::HELP.contains(&format!("{name} {{")),
            "help lacks {name}"
        );
    }
    assert!(api::validate("checkpoint.read", &serde_json::json!({})).is_ok());
    assert!(api::validate("checkpoint.read", &serde_json::json!({"text":"x"})).is_err());
    assert!(api::validate(
        "checkpoint.write",
        &serde_json::json!({"text":"## Next step"})
    )
    .is_ok());
    assert!(api::validate("checkpoint.write", &serde_json::json!({"text":7})).is_err());
    assert!(api::validate("checkpoint.write", &serde_json::json!({"body":"x"})).is_err());
    // An Operator session (no Mono) cannot reach either one.
    for name in ["checkpoint.read", "checkpoint.write"] {
        assert!(
            crate::app_access::validate_operator(name, &serde_json::json!({"text":"x"})).is_err(),
            "{name} must need a Mono"
        );
    }
}

#[test]
fn the_context_block_carries_the_checkpoint_only_when_there_is_one() {
    let mut roster = Roster::default();
    let mono = roster.create(vec!["/p".into()]).clone();
    let mut files = files::AgentFiles {
        id: mono.id.clone(),
        dir: String::new(),
        soul: None,
        soul_hash: String::new(),
        memory: "- 2026-01-01 · likes tea".into(),
        memory_hash: String::new(),
        memory_path: String::new(),
        checkpoint: String::new(),
        board: String::new(),
        playbook: String::new(),
        playbook_hash: String::new(),
        topics: Vec::new(),
    };
    let exe = std::path::Path::new("/bin/app");
    let without = context(&mono, &files, exe, true, None);
    assert!(!without.contains("<checkpoint>"));
    files.checkpoint = "  \n".into();
    assert_eq!(context(&mono, &files, exe, true, None), without);
    files.checkpoint = "## Next step\nmerge #12\n".into();
    let with = context(&mono, &files, exe, true, None);
    assert!(with.contains("<checkpoint>"), "{with}");
    assert!(with.contains("merge #12"));
    // After the memory, inside the block.
    assert!(with.find("</memory>").unwrap() < with.find("<checkpoint>").unwrap());
    assert!(with.find("</checkpoint>").unwrap() < with.find("</monocode_context>").unwrap());
    // Memory's own text is untouched by the checkpoint.
    assert!(with.contains("likes tea"));
    // The same file gives the same block, so the hash-gated re-send stays quiet on normal turns.
    assert_eq!(with, context(&mono, &files, exe, true, None));
}

#[test]
fn the_board_tools_are_app_actions_with_their_own_inputs() {
    for name in ["board.list", "board.add", "board.update", "board.done"] {
        assert!(
            bridge::HELP.contains(&format!("{name} {{")),
            "help lacks {name}"
        );
        // An Operator session (no Mono) has no board.
        assert!(
            crate::app_access::validate_operator(name, &serde_json::json!({})).is_err(),
            "{name} must need a Mono"
        );
    }
    // Flags and lists pass validation; `board::handle` checks their types.
    assert!(api::validate("board.list", &serde_json::json!({"all": true, "limit": 5})).is_ok());
    assert!(api::validate(
        "board.add",
        &serde_json::json!({"title": "x", "links": ["https://a"], "waitingOn": "user"})
    )
    .is_ok());
    assert!(api::validate(
        "board.add",
        &serde_json::json!({"title": "x", "mono": "m2"})
    )
    .is_err());
    assert!(api::validate("board.done", &serde_json::json!({"id": "t1", "state": "x"})).is_err());
    // The rules name the board and keep it apart from memory.
    let rules = instructions(
        &Roster::default().create(vec!["/p".into()]).clone(),
        std::path::Path::new("/bin/app"),
    );
    assert!(
        rules.contains("board.add") && rules.contains("never copy board items"),
        "{rules}"
    );
}

#[test]
fn the_context_block_carries_the_board_after_the_checkpoint() {
    let mut roster = Roster::default();
    let mono = roster.create(vec!["/p".into()]).clone();
    let mut files = files::AgentFiles {
        id: mono.id.clone(),
        dir: String::new(),
        soul: None,
        soul_hash: String::new(),
        memory: String::new(),
        memory_hash: String::new(),
        memory_path: String::new(),
        checkpoint: "## Next step\nship".into(),
        board: String::new(),
        playbook: String::new(),
        playbook_hash: String::new(),
        topics: Vec::new(),
    };
    let exe = std::path::Path::new("/bin/app");
    assert!(!context(&mono, &files, exe, true, None).contains("<board>"));
    let item = board::Item {
        id: "t1".into(),
        mono_id: mono.id.clone(),
        title: "PR #3 waiting for CI".into(),
        state: board::State::Waiting,
        waiting_on: Some("CI".into()),
        ..Default::default()
    };
    files.board = board::section(&[item]);
    let with = context(&mono, &files, exe, true, None);
    assert!(
        with.contains("[waiting on CI] PR #3 waiting for CI"),
        "{with}"
    );
    assert!(with.find("</checkpoint>").unwrap() < with.find("<board>").unwrap());
    assert!(with.find("</board>").unwrap() < with.find("</monocode_context>").unwrap());
}

#[test]
fn recall_search_is_an_app_action_for_monos_only() {
    assert!(bridge::HELP.contains("recall.search {query,since?,project?,limit?}"));
    assert!(api::validate(
        "recall.search",
        &serde_json::json!({"query": "deploy", "limit": 5, "since": "2026-01-01", "project": "/p"})
    )
    .is_ok());
    assert!(api::validate(
        "recall.search",
        &serde_json::json!({"query": "x", "kinds": "user"})
    )
    .is_err());
    assert!(api::validate("recall.search", &serde_json::json!({"query": 3})).is_err());
    assert!(crate::app_access::validate_operator(
        "recall.search",
        &serde_json::json!({"query": "x"})
    )
    .is_err());
    let rules = instructions(
        &Roster::default().create(vec!["/p".into()]).clone(),
        std::path::Path::new("/bin/app"),
    );
    assert!(rules.contains("recall.search"), "{rules}");
}

#[test]
fn memory_actions_take_the_fact_fields_and_review_takes_nothing() {
    use super::api::validate;
    assert!(validate(
        "memory.add",
        &serde_json::json!({"fact": "x", "why": "y", "how": "z", "type": "gotcha", "source": "PR 1", "confidence": "disputed", "until": "2027-01-01", "topic": "ops"})
    )
    .is_ok());
    assert!(validate(
        "memory.replace",
        &serde_json::json!({"find": "x", "fact": "y", "why": "z"})
    )
    .is_ok());
    assert!(validate("memory.review", &serde_json::json!({})).is_ok());
    assert!(validate("memory.review", &serde_json::json!({"all": true})).is_err());
    assert!(validate(
        "memory.remove",
        &serde_json::json!({"find": "x", "why": "y"})
    )
    .is_err());
    // The help names the format, the marks and the cleanup rule.
    for needle in ["memory.review {}", "✔", "why …", "never remove a fact"] {
        assert!(super::bridge::HELP.contains(needle), "{needle}");
    }
}

fn launched(session_id: i64) -> Launch {
    serde_json::from_value(serde_json::json!({
        "sessionId": session_id,
        "cwd": "/shared",
        "title": "t",
        "harness": "codex",
        "originTurn": 0,
        "notifyOnComplete": false,
    }))
    .unwrap()
}

#[test]
fn a_mono_sees_only_peers_launches_as_not_its_own() {
    // Two Monos share a project: A must not report B's session (issue #298).
    let mut roster = Roster::default();
    for id in ["a", "b"] {
        roster.monos.push(Mono {
            id: id.into(),
            projects: vec!["/shared".into()],
            ..Default::default()
        });
    }
    roster.get_mut("a").unwrap().launches = vec![launched(1), launched(2)];
    roster.get_mut("b").unwrap().launches = vec![launched(3), launched(2)];
    let for_a = roster.others_launches("a");
    assert!(for_a.contains(&3), "B's session is left with B");
    assert!(
        !for_a.contains(&1) && !for_a.contains(&2),
        "A keeps its own"
    );
    let for_b = roster.others_launches("b");
    assert!(for_b.contains(&1) && !for_b.contains(&3) && !for_b.contains(&2));
    assert!(roster.others_launches("missing").len() == 3);
}

#[test]
fn new_mono_has_heartbeat_off_and_saved_choices_are_kept() {
    assert_eq!(Mono::default().heartbeat_minutes, 0);
    let saved: Mono = serde_json::from_str(r#"{"id":"a","heartbeatMinutes":60}"#).unwrap();
    assert_eq!(saved.heartbeat_minutes, 60);
    let off: Mono = serde_json::from_str(r#"{"id":"a","heartbeatMinutes":0}"#).unwrap();
    assert_eq!(off.heartbeat_minutes, 0);
    let legacy: Mono = serde_json::from_str(r#"{"id":"a"}"#).unwrap();
    assert_eq!(legacy.heartbeat_minutes, heartbeat::DEFAULT_MINUTES);
}

#[test]
fn existing_monos_heartbeat_is_turned_off_once_and_the_interval_is_remembered() {
    let temp = tempfile::tempdir().unwrap();
    let db = Store::open(&temp.path().join("native.sqlite")).unwrap();
    // A roster saved before the migration: 120, 60, one with no field (reads 30) and one off.
    db.save_setting(
        "mono-roster",
        r#"{"monos":[{"id":"a","heartbeatMinutes":120},{"id":"b"},{"id":"c","heartbeatMinutes":0},{"id":"d","heartbeatMinutes":60}]}"#,
    )
    .unwrap();
    let mut roster = Roster::load(&db).unwrap();
    for id in ["a", "b", "c", "d"] {
        assert_eq!(roster.get(id).unwrap().heartbeat_minutes, 0, "{id}");
    }
    // The interval each had is kept, and the switch turns back on with it.
    assert_eq!(roster.get("a").unwrap().heartbeat_on_minutes(), 120);
    assert_eq!(
        roster.get("b").unwrap().heartbeat_on_minutes(),
        heartbeat::DEFAULT_MINUTES
    );
    assert_eq!(
        roster.get("c").unwrap().heartbeat_on_minutes(),
        heartbeat::DEFAULT_MINUTES
    );
    assert_eq!(roster.get("d").unwrap().heartbeat_on_minutes(), 60);
    // The migration saved the roster and its marker: a load that follows changes nothing.
    assert!(db.setting("mono-heartbeat-default-off").unwrap().is_some());
    let mono = roster.get_mut("a").unwrap();
    let minutes = mono.heartbeat_on_minutes();
    mono.set_heartbeat_minutes(minutes);
    assert_eq!(mono.heartbeat_minutes, 120);
    roster.save(&db).unwrap();
    let again = Roster::load(&db).unwrap();
    assert_eq!(again.get("a").unwrap().heartbeat_minutes, 120);
    assert_eq!(again.get("d").unwrap().heartbeat_minutes, 0);
    // Turning it off by hand remembers the interval it had.
    let mut roster = again;
    roster.get_mut("a").unwrap().set_heartbeat_minutes(15);
    roster.get_mut("a").unwrap().set_heartbeat_minutes(0);
    assert_eq!(roster.get("a").unwrap().heartbeat_on_minutes(), 15);
}

#[test]
fn the_heartbeat_marker_survives_a_roster_rewritten_by_an_older_build() {
    let temp = tempfile::tempdir().unwrap();
    let db = Store::open(&temp.path().join("native.sqlite")).unwrap();
    db.save_setting(
        "mono-roster",
        r#"{"monos":[{"id":"a","heartbeatMinutes":60}]}"#,
    )
    .unwrap();
    Roster::load(&db).unwrap();
    // An older build knows neither new field and writes the roster back with an interval on.
    db.save_setting(
        "mono-roster",
        r#"{"monos":[{"id":"a","heartbeatMinutes":15}]}"#,
    )
    .unwrap();
    assert_eq!(
        Roster::load(&db)
            .unwrap()
            .get("a")
            .unwrap()
            .heartbeat_minutes,
        15
    );
}

#[test]
fn a_fresh_install_is_marked_and_a_new_mono_is_left_alone() {
    let temp = tempfile::tempdir().unwrap();
    let fresh = Store::open(&temp.path().join("fresh.sqlite")).unwrap();
    let mut roster = Roster::load(&fresh).unwrap();
    assert!(fresh
        .setting("mono-heartbeat-default-off")
        .unwrap()
        .is_some());
    roster.create(vec![]);
    roster.monos[0].heartbeat_minutes = 30;
    roster.save(&fresh).unwrap();
    assert_eq!(Roster::load(&fresh).unwrap().monos[0].heartbeat_minutes, 30);
}
