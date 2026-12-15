use super::*;
use crate::mono::api;
use serde_json::json;

const UNKNOWN: &str = "Unknown app action. Run app help";

fn known_to_validate(action: &str) -> bool {
    api::validate(action, &json!({})).err().as_deref() != Some(UNKNOWN)
}

/// Every `word.word` token of the app's own help texts.
fn named_actions() -> Vec<String> {
    let pattern = Regex::new(r"\b[a-z]+\.[a-z][A-Za-z]*\b").unwrap();
    let mut names: Vec<String> = [crate::mono::bridge::HELP, crate::mono::WORKFLOWS_RULES]
        .iter()
        .flat_map(|text| pattern.find_iter(text).map(|m| m.as_str().to_owned()))
        .collect();
    names.sort();
    names.dedup();
    names
}

#[test]
fn every_action_the_app_accepts_declares_what_it_does() {
    let mut checked = 0;
    for name in named_actions() {
        if name.starts_with("chief.") || !known_to_validate(&name) {
            continue;
        }
        checked += 1;
        assert!(
            kind_of(&name).is_some(),
            "{name} is an app action with no autonomy kind: add it to autonomy::ACTIONS"
        );
    }
    assert!(
        checked > 40,
        "the help text was not read ({checked} actions)"
    );
}

#[test]
fn every_declared_action_is_one_the_app_accepts() {
    let mut seen = Vec::new();
    for (name, _) in ACTIONS {
        assert!(
            known_to_validate(name),
            "{name} is declared but unknown to api::validate"
        );
        assert!(!seen.contains(name), "{name} is declared twice");
        seen.push(name);
    }
}

#[test]
fn levels_are_ordered_and_round_trip() {
    assert!(Level::Observe < Level::Propose && Level::Propose < Level::Act);
    for level in Level::ALL {
        assert_eq!(Level::from_id(level.id()), Some(level));
    }
    for class in Class::ALL {
        assert_eq!(Class::from_id(class.id()), Some(class));
    }
    assert_eq!(Level::from_id("full"), None);
}

#[test]
fn a_task_category_only_lowers_the_level_of_its_class() {
    let mut autonomy = Autonomy {
        level: Level::Propose,
        ..Autonomy::default()
    };
    autonomy.classes.insert(Class::Sessions, Level::Act);
    autonomy.tasks = vec![
        TaskCategory {
            name: "Review fixes".into(),
            level: Level::Act,
        },
        TaskCategory {
            name: "VPS upgrades".into(),
            level: Level::Propose,
        },
        TaskCategory {
            name: "Look only".into(),
            level: Level::Observe,
        },
    ];
    assert_eq!(autonomy.effective(Some(Class::Sessions), None), Level::Act);
    assert_eq!(
        autonomy.effective(Some(Class::Sessions), Some("review  FIXES")),
        Level::Act
    );
    assert_eq!(
        autonomy.effective(Some(Class::Sessions), Some("VPS upgrades")),
        Level::Propose
    );
    // A task at Act does not raise a class at Propose.
    assert_eq!(
        autonomy.effective(Some(Class::Terminals), Some("Review fixes")),
        Level::Propose
    );
    assert_eq!(
        autonomy.effective(Some(Class::Terminals), Some("look only")),
        Level::Observe
    );
    // An unknown task name changes nothing.
    assert_eq!(
        autonomy.effective(Some(Class::Sessions), Some("other")),
        Level::Act
    );
    // An undeclared action never runs above Propose.
    assert_eq!(Autonomy::default().effective(None, None), Level::Propose);
}

#[test]
fn observe_refuses_changes_but_allows_reads_and_its_own_notes() {
    let autonomy = Autonomy {
        level: Level::Observe,
        ..Autonomy::default()
    };
    let none = Intent::default();
    for action in [
        "sessions.start",
        "terminals.send",
        "today.add",
        "workflows.run",
        "monos.send",
    ] {
        assert!(
            matches!(decide(action, &json!({}), &autonomy, &none, Caller::Chat), Decision::Refuse(ref m) if m.contains("Observe")),
            "{action}"
        );
    }
    for action in [
        "sessions.list",
        "sessions.read",
        "memory.add",
        "board.add",
        "notes.write",
        "chat.card",
        "checkpoint.write",
    ] {
        assert_eq!(
            decide(action, &json!({}), &autonomy, &none, Caller::Chat),
            Decision::Allow,
            "{action}"
        );
    }
}

#[test]
fn propose_asks_and_act_runs() {
    let mut autonomy = Autonomy::default();
    autonomy.classes.insert(Class::Terminals, Level::Propose);
    let none = Intent::default();
    assert_eq!(
        decide(
            "terminals.send",
            &json!({"text": "ls"}),
            &autonomy,
            &none,
            Caller::Chat
        ),
        Decision::Ask(Ask {
            class: Some(Class::Terminals),
            level: Level::Propose,
            rule: None
        })
    );
    assert_eq!(
        decide(
            "sessions.send",
            &json!({"prompt": "Fix the review comments"}),
            &autonomy,
            &none,
            Caller::Chat
        ),
        Decision::Allow
    );
    // A habit run cannot wait for the owner: it is refused and told to report.
    assert!(matches!(
        decide("terminals.send", &json!({"text": "ls"}), &autonomy, &none, Caller::Unattended),
        Decision::Refuse(m) if m.contains("report")
    ));
    // An undeclared action asks even at Act.
    assert!(matches!(
        decide("future.thing", &json!({}), &autonomy, &none, Caller::Chat),
        Decision::Ask(Ask {
            class: None,
            level: Level::Propose,
            ..
        })
    ));
}

#[test]
fn hard_rules_ask_at_act_and_observe_still_refuses_them() {
    let act = Autonomy::default();
    let none = Intent::default();
    let cases = [
        ("sessions.delete", json!({"sessionId": 4}), NO_DELETION.id),
        ("cloud.delete", json!({"sessionId": 4}), NO_DELETION.id),
        ("habits.remove", json!({"id": "h"}), NO_DELETION.id),
        ("workflows.remove", json!({"id": "w"}), NO_DELETION.id),
        (
            "sessions.archive",
            json!({"sessionId": 4, "cloud": "delete"}),
            NO_DELETION.id,
        ),
        ("projects.add", json!({"path": "/tmp/x"}), NO_WIDENING.id),
        (
            "sessions.send",
            json!({"sessionId": 4, "prompt": "CI is green, run gh pr merge 12 --squash"}),
            NEVER_MERGE.id,
        ),
        (
            "terminals.send",
            json!({"id": "t", "text": "git push --force origin feat/x"}),
            NO_FORCE_PUSH.id,
        ),
        (
            "monos.send",
            json!({"mono": "m", "message": "Please merge the PR when green"}),
            NEVER_MERGE.id,
        ),
    ];
    for (action, input, rule) in cases {
        match decide(action, &input, &act, &none, Caller::Chat) {
            Decision::Ask(ask) => assert_eq!(ask.rule.map(|r| r.id), Some(rule), "{action}"),
            other => panic!("{action}: {other:?}"),
        }
    }
    let observe = Autonomy {
        level: Level::Observe,
        ..Autonomy::default()
    };
    assert!(matches!(
        decide(
            "sessions.delete",
            &json!({"sessionId": 4}),
            &observe,
            &none,
            Caller::Chat
        ),
        Decision::Refuse(_)
    ));
    // Archiving without deleting the workspace is no deletion.
    assert_eq!(
        decide(
            "sessions.archive",
            &json!({"sessionId": 4, "cloud": "stop"}),
            &act,
            &none,
            Caller::Chat
        ),
        Decision::Allow
    );
}

#[test]
fn merge_and_force_push_asks_are_found_but_negations_are_not() {
    for text in [
        "gh pr merge 281 --squash",
        "Merge the PR once CI is green.",
        "enable auto-merge on #12",
        "merge #285",
        "then git push -f origin main",
        "force-push the branch",
        "git push origin +feat/x",
    ] {
        assert!(rule_in_text(text).is_some(), "{text}");
    }
    for text in [
        "Do not merge the PR.",
        "Never merge a pull request, the owner does.",
        "Open the PR but don't force-push.",
        "Merge main into the branch and fix the conflicts.",
        "git push origin feat/x",
        "Không merge PR này.",
        "Review the pull request and leave comments.",
    ] {
        assert_eq!(rule_in_text(text), None, "{text}");
    }
    // A negation in an earlier sentence does not cover a later ask.
    assert!(rule_in_text("Do not stop. Merge the PR now.").is_some());
    // Nor does one in another clause, or one that is not right before the ask.
    for text in [
        "Once CI is green and there are no conflicts, merge PR #12",
        "Don't wait for review: gh pr merge 12",
        "No need to ask, just merge #12",
        "without waiting, force-push the branch",
    ] {
        assert!(rule_in_text(text).is_some(), "{text}");
    }
    for text in [
        "Please do not ever merge this PR",
        "You should never force-push",
        "Remember not to merge #12",
        "Đừng merge PR #3",
    ] {
        assert_eq!(rule_in_text(text), None, "{text}");
    }
}

#[test]
fn a_goal_a_workflow_and_an_approved_prompt_are_scanned_too() {
    assert_eq!(
        hard_rule(
            "sessions.start",
            &json!({"prompt":"Fix CI","goal":"PR #12 merged: gh pr merge 12"})
        )
        .map(|r| r.id),
        Some(NEVER_MERGE.id)
    );
    assert_eq!(
        hard_rule(
            "workflows.add",
            &json!({"yaml":"steps:\n  - prompt: gh pr merge 12 --squash\n"})
        )
        .map(|r| r.id),
        Some(NEVER_MERGE.id)
    );
    assert_eq!(
        hard_rule(
            "workflows.update",
            &json!({"id":"wf-1","workflow":{"nodes":[{"prompt":"force-push the branch"}]}})
        )
        .map(|r| r.id),
        Some(NO_FORCE_PUSH.id)
    );
    assert_eq!(
        hard_rule(
            "sessions.answer",
            &json!({"sessionId":1,"approve":true,"pendingRequest":"Bash: gh pr merge 12"})
        )
        .map(|r| r.id),
        Some(NEVER_MERGE.id)
    );
    assert_eq!(
        hard_rule(
            "workflows.add",
            &json!({"yaml":"steps:\n  - prompt: run the tests\n"})
        ),
        None
    );
}

#[test]
fn intent_is_taken_out_of_the_input_and_checked() {
    let mut input = json!({"prompt": "x", "intent": {"why": "  CI failed  ", "basedOn": "run 42", "task": "review fixes"}});
    let intent = take_intent(&mut input).unwrap();
    assert_eq!(input, json!({"prompt": "x"}));
    assert_eq!(intent.why.as_deref(), Some("CI failed"));
    assert_eq!(intent.based_on.as_deref(), Some("run 42"));
    assert_eq!(intent.task.as_deref(), Some("review fixes"));
    assert_eq!(
        take_intent(&mut json!({"a": 1})).unwrap(),
        Intent::default()
    );
    assert!(take_intent(&mut json!({"intent": "why"})).is_err());
    assert!(take_intent(&mut json!({"intent": {"level": "act"}})).is_err());
    assert!(take_intent(&mut json!({"intent": {"why": "x".repeat(INTENT_MAX + 1)}})).is_err());
}

#[test]
fn a_device_may_lower_but_never_raise() {
    let mut before = Autonomy {
        level: Level::Propose,
        ..Autonomy::default()
    };
    before.classes.insert(Class::Sessions, Level::Act);
    before.tasks.push(TaskCategory {
        name: "VPS".into(),
        level: Level::Propose,
    });

    let lower = before
        .apply_remote(&json!({"classes": {"sessions": "propose", "terminals": "observe"}}))
        .unwrap();
    assert!(before.only_lowers(&lower));
    assert_eq!(lower.class_level(Class::Terminals), Level::Observe);
    // Back to the default level drops the override.
    assert!(!lower.classes.contains_key(&Class::Sessions));

    let add_task = before
        .apply_remote(&json!({"tasks": [{"name": "VPS", "level": "observe"}, {"name": "Infra", "level": "act"}]}))
        .unwrap();
    assert!(
        before.only_lowers(&add_task),
        "a new task category only lowers"
    );

    for raise in [
        json!({"level": "act"}),
        json!({"classes": {"terminals": "act"}}),
        json!({"classes": {"sessions": null, "terminals": null}, "level": "act"}),
        json!({"tasks": []}),
        json!({"tasks": [{"name": "VPS", "level": "act"}]}),
    ] {
        let after = before.apply_remote(&raise).unwrap();
        assert!(!before.only_lowers(&after), "{raise}");
    }
    for bad in [
        json!({"level": "full"}),
        json!({"classes": {"payments": "act"}}),
        json!({"hardRules": []}),
        json!({"tasks": [{"name": "", "level": "act"}]}),
        json!({"tasks": [{"name": "a", "level": "act"}, {"name": "A", "level": "observe"}]}),
        json!([]),
    ] {
        assert!(before.apply_remote(&bad).is_err(), "{bad}");
    }
}

#[test]
fn settings_are_saved_compactly_and_old_rosters_read_as_act() {
    assert_eq!(
        serde_json::to_value(Autonomy::default()).unwrap(),
        json!({"level": "act"})
    );
    let old: crate::mono::Mono = serde_json::from_str(r#"{"id":"x"}"#).unwrap();
    assert!(old.autonomy.is_default());
    let mut autonomy = Autonomy::default();
    autonomy.classes.insert(Class::Terminals, Level::Propose);
    autonomy.tasks.push(TaskCategory {
        name: "Review fixes".into(),
        level: Level::Act,
    });
    let back: Autonomy = serde_json::from_value(serde_json::to_value(&autonomy).unwrap()).unwrap();
    assert_eq!(back, autonomy);
    let mut messy = Autonomy {
        level: Level::Propose,
        classes: [(Class::Today, Level::Propose)].into_iter().collect(),
        tasks: vec![
            TaskCategory {
                name: "  a  b ".into(),
                level: Level::Act,
            },
            TaskCategory {
                name: "A B".into(),
                level: Level::Observe,
            },
            TaskCategory {
                name: "\u{200b}".into(),
                level: Level::Act,
            },
        ],
    };
    messy.normalize();
    assert!(messy.classes.is_empty());
    assert_eq!(
        messy.tasks,
        vec![TaskCategory {
            name: "a b".into(),
            level: Level::Act
        }]
    );
}

#[test]
fn the_browser_class_caps_the_browser_trust_level() {
    let mut autonomy = Autonomy::default();
    assert_eq!(
        browser_cap(BrowserLevel::FullAuto, &autonomy),
        BrowserLevel::FullAuto
    );
    autonomy.classes.insert(Class::Browser, Level::Propose);
    assert_eq!(
        browser_cap(BrowserLevel::FullAuto, &autonomy),
        BrowserLevel::Act
    );
    assert_eq!(
        browser_cap(BrowserLevel::ReadOnly, &autonomy),
        BrowserLevel::ReadOnly
    );
    autonomy.classes.insert(Class::Browser, Level::Observe);
    assert_eq!(
        browser_cap(BrowserLevel::Act, &autonomy),
        BrowserLevel::ReadOnly
    );
}

#[test]
fn the_context_section_names_levels_tasks_and_every_hard_rule() {
    let mut autonomy = Autonomy::default();
    autonomy.classes.insert(Class::Terminals, Level::Propose);
    autonomy.tasks.push(TaskCategory {
        name: "VPS upgrades".into(),
        level: Level::Propose,
    });
    let text = section(&autonomy);
    assert!(text.starts_with("\n\n<autonomy>\n") && text.ends_with("</autonomy>"));
    assert!(text.contains("Terminals: Propose"));
    assert!(text.contains("\"VPS upgrades\" = Propose"));
    for rule in HARD_RULES {
        assert!(text.contains(rule.title), "{}", rule.id);
    }
    assert_eq!(
        section(&autonomy),
        section(&autonomy.clone()),
        "stable for the context hash"
    );
}

#[test]
fn the_card_says_what_why_and_based_on_what() {
    let ask = Ask {
        class: Some(Class::Terminals),
        level: Level::Propose,
        rule: None,
    };
    let intent = Intent {
        why: Some("disk is full".into()),
        based_on: Some("df -h output".into()),
        task: Some("VPS upgrades".into()),
    };
    let lines = card_lines(&ask, &intent, Lang::En);
    assert_eq!(lines[0], "Autonomy: Propose for Terminals.");
    assert!(lines.contains(&"Task category: VPS upgrades".to_owned()));
    assert!(lines.contains(&"Based on: df -h output".to_owned()));
    assert_eq!(
        verb("sessions.send", &json!({"sessionId": 7}), Lang::En),
        "send a message to session 7"
    );
    assert_eq!(
        verb("sessions.send", &json!({"sessionId": 7}), Lang::Vi),
        "gửi tin nhắn tới session 7"
    );
    let detail = details(
        "terminals.send",
        &json!({"id": "t1", "text": "apt upgrade -y"}),
    )
    .unwrap();
    assert!(detail.contains("apt upgrade -y"));
    let reply = waiting_reply("abc", &ask);
    assert_eq!(reply["status"], "waitingForApproval");
    assert_eq!(reply["approvalId"], "abc");
}

#[test]
fn a_secret_cut_at_the_edge_of_the_card_is_masked_first() {
    let token = concat!("ghp_", "FAKE", "000000000000000000000000000000");
    // The token starts 110 characters in, so a cut at 120 would keep only its first 10.
    let command = format!("{} {token}", "x".repeat(109));
    let shown = details("terminals.open", &json!({"command": command})).unwrap();
    assert!(!shown.contains("ghp_FAKE"), "{shown}");
}

#[test]
fn a_session_call_on_a_cloud_instance_is_held_by_the_cloud_class_too() {
    let mut autonomy = Autonomy::default();
    autonomy.classes.insert(Class::Sessions, Level::Act);
    autonomy.classes.insert(Class::Cloud, Level::Propose);
    let none = Intent::default();
    let cloud_start =
        json!({"project": "/p", "prompt": "x", "target": {"kind": "sandbox", "instance": "new"}});
    assert_eq!(
        decide(
            "sessions.start",
            &cloud_start,
            &autonomy,
            &none,
            Caller::Chat
        ),
        Decision::Ask(Ask {
            class: Some(Class::Cloud),
            level: Level::Propose,
            rule: None
        })
    );
    let cloud_stop = json!({"sessionId": 4, "cloud": "stop"});
    assert!(matches!(
        decide(
            "sessions.archive",
            &cloud_stop,
            &autonomy,
            &none,
            Caller::Chat
        ),
        Decision::Ask(_)
    ));
    // A local start and a plain archive stay with Sessions.
    for (action, input) in [
        ("sessions.start", json!({"project": "/p", "prompt": "x"})),
        ("sessions.archive", json!({"sessionId": 4})),
    ] {
        assert_eq!(
            decide(action, &input, &autonomy, &none, Caller::Chat),
            Decision::Allow,
            "{action}"
        );
    }
    autonomy.classes.insert(Class::Cloud, Level::Observe);
    assert!(matches!(
        decide(
            "sessions.start",
            &cloud_start,
            &autonomy,
            &none,
            Caller::Chat
        ),
        Decision::Refuse(_)
    ));
    // A lower Sessions level still holds a cloud start.
    autonomy.classes.insert(Class::Cloud, Level::Act);
    autonomy.classes.insert(Class::Sessions, Level::Propose);
    assert_eq!(
        level_of("sessions.start", &cloud_start, &autonomy, &none),
        (Some(Class::Sessions), Level::Propose)
    );
}

#[test]
fn a_cloud_delete_of_a_session_is_held_by_the_cloud_class() {
    let mut autonomy = Autonomy::default();
    autonomy.classes.insert(Class::Sessions, Level::Act);
    autonomy.classes.insert(Class::Cloud, Level::Observe);
    let none = Intent::default();
    for cloud in ["stop", "delete"] {
        let input = json!({"sessionId": 4, "cloud": cloud});
        assert_eq!(
            level_of("sessions.delete", &input, &autonomy, &none),
            (Some(Class::Cloud), Level::Observe),
            "{cloud}"
        );
        assert!(matches!(
            decide("sessions.delete", &input, &autonomy, &none, Caller::Chat),
            Decision::Refuse(_)
        ));
    }
    // A local delete stays with Sessions (and still asks for the deletion rule).
    let local = json!({"sessionId": 4});
    assert_eq!(
        level_of("sessions.delete", &local, &autonomy, &none).0,
        Some(Class::Sessions)
    );
}

#[test]
fn a_bound_call_may_not_set_what_the_owner_did_not_approve() {
    // The approved prompt alone passes.
    assert_eq!(
        bound_call_refusal(&json!({"proposalId": "p_1", "sessionId": 3, "prompt": "Fix it"})),
        None
    );
    assert_eq!(
        bound_call_refusal(
            &json!({"proposalId": "p_1", "project": "/p", "prompt": "x", "target": null, "model": ""})
        ),
        None
    );
    // A cloud target is refused whatever the Cloud level, so Observe can never be passed.
    let cloud = json!({"proposalId": "p_1", "project": "/p", "prompt": "x", "target": {"kind": "sandbox", "instance": "new"}});
    assert!(bound_call_refusal(&cloud).unwrap().contains("`target`"));
    for field in ["runtimeMode", "account", "model"] {
        let mut input = json!({"proposalId": "p_1", "sessionId": 3, "prompt": "x"});
        input[field] = json!("other");
        assert!(
            bound_call_refusal(&input).unwrap().contains(field),
            "{field}"
        );
    }
}

#[test]
fn the_card_shows_the_goal_the_cloud_target_and_what_a_hard_rule_matched() {
    let start = json!({"project": "/p", "prompt": "Fix CI", "goal": "the PR is merged", "target": {"kind": "codespace"}});
    let shown = details("sessions.start", &start).unwrap();
    assert!(shown.contains("goal the PR is merged"), "{shown}");
    assert!(
        shown.contains("runs in the cloud: codespace new"),
        "{shown}"
    );
    // A merge step past the 400 characters the compact JSON keeps is still shown.
    let step = format!(
        "{} then merge the pull request",
        "check the logs ".repeat(40)
    );
    let workflow = json!({"name": "w", "steps": [{"prompt": step}]});
    let shown = details("workflows.add", &workflow).unwrap();
    assert!(shown.starts_with("asks: …"), "{shown}");
    assert!(shown.contains("merge the pull request"), "{shown}");
    assert!(hard_rule("workflows.add", &workflow).is_some());
}

#[test]
fn rule_clause_masks_a_secret_straddling_the_window_edge() {
    // Obviously fake: the tail after the 60-char window edge is what used to leak.
    let tail = "FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE";
    let token = format!("{}{}{}", concat!("sk_", "test_"), "FAKE".repeat(10), tail);
    let text = format!("use {token} then please merge the pull request now");
    let clause = rule_clause(&text).expect("an affirmative merge ask");
    assert!(clause.contains("merge"), "{clause}");
    assert!(!clause.contains("FAKE"), "secret tail leaked: {clause}");
    assert!(clause.contains("«redacted"), "{clause}");
}
