use super::*;
use crate::mono::api;
use regex::Regex;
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
fn classes_round_trip() {
    for class in Class::ALL {
        assert_eq!(Class::from_id(class.id()), Some(class));
    }
    assert_eq!(Class::from_id("full"), None);
}

#[test]
fn every_declared_action_runs_unless_it_touches_a_hard_rule() {
    for (action, input) in [
        ("sessions.start", json!({"prompt": "x"})),
        ("terminals.send", json!({"text": "apt upgrade -y"})),
        ("projects.add", json!({"path": "/tmp/x"})),
        ("sessions.archive", json!({"sessionId": 4, "cloud": "stop"})),
        ("sessions.answer", json!({"sessionId": 1, "approve": true})),
        ("sessions.list", json!({})),
        ("memory.add", json!({})),
    ] {
        assert_eq!(
            decide(action, &input, Caller::Chat),
            Decision::Allow,
            "{action} {input}"
        );
    }
}

#[test]
fn merge_force_push_and_deletion_ask_and_a_habit_run_is_refused() {
    let cases = [
        ("sessions.delete", json!({"sessionId": 4}), NO_DELETION.id),
        ("cloud.delete", json!({"sessionId": 4}), NO_DELETION.id),
        ("habits.remove", json!({"id": "h"}), NO_DELETION.id),
        ("workflows.remove", json!({"id": "w"}), NO_DELETION.id),
        ("today.deleteNote", json!({"id": "n"}), NO_DELETION.id),
        (
            "sessions.archive",
            json!({"sessionId": 4, "cloud": "delete"}),
            NO_DELETION.id,
        ),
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
        match decide(action, &input, Caller::Chat) {
            Decision::Ask(ask) => assert_eq!(ask.rule.id, rule, "{action}"),
            other => panic!("{action}: {other:?}"),
        }
        // Nobody can answer a card in a habit run or heartbeat.
        assert!(
            matches!(
                decide(action, &input, Caller::Unattended),
                Decision::Refuse(m) if m.contains("habit run or heartbeat")
            ),
            "{action}"
        );
    }
}

#[test]
fn an_undeclared_action_is_refused() {
    assert!(matches!(
        decide("future.thing", &json!({}), Caller::Chat),
        Decision::Refuse(m) if m.contains("does not know")
    ));
}

#[test]
fn the_hard_rules_stay_and_only_no_widening_is_retired() {
    assert_eq!(
        HARD_RULES.map(|r| r.id),
        [
            NEVER_MERGE.id,
            NO_FORCE_PUSH.id,
            PAYMENTS_ASK.id,
            NO_CREDENTIALS.id,
            NO_DELETION.id,
            VAULT_CHANGES.id
        ]
    );
    assert!(NO_CREDENTIALS
        .enforced
        .contains("refused at every browser level"));
    assert_eq!(rule_by_id("payments-ask"), Some(&PAYMENTS_ASK));
    assert_eq!(rule_by_id("never-merge"), Some(&NEVER_MERGE));
    assert!(rule_by_id("no-widening").is_some_and(|r| r.title.contains("removed")));
    assert_eq!(rule_by_id("nope"), None);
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
fn a_roster_saved_with_autonomy_settings_still_loads() {
    let old: crate::mono::Mono = serde_json::from_str(
        r#"{"id":"x","autonomy":{"level":"observe","classes":{"terminals":"propose"},"tasks":[{"name":"VPS upgrades","level":"propose"}]},"quickActions":[{"id":"qa1","name":"Upgrade","prompt":"Upgrade the VPS","category":"VPS upgrades"}],"quickTurns":[{"message":"m1","category":"VPS upgrades","level":"propose"}]}"#,
    )
    .unwrap();
    assert_eq!(old.id, "x");
    assert_eq!(old.quick_actions.len(), 1);
    assert_eq!(old.quick_actions[0].prompt, "Upgrade the VPS");
    let saved = serde_json::to_value(&old).unwrap();
    assert!(saved.get("autonomy").is_none(), "{saved}");
    assert!(saved.get("quickTurns").is_none(), "{saved}");
    assert!(
        saved["quickActions"][0].get("category").is_none(),
        "{saved}"
    );
}

#[test]
fn the_context_section_names_every_hard_rule() {
    let text = section();
    assert!(text.starts_with("\n\n<autonomy>\n") && text.ends_with("</autonomy>"));
    for rule in HARD_RULES {
        assert!(text.contains(rule.title), "{}", rule.id);
    }
    assert!(!text.contains("widen"), "{text}");
    assert!(text.contains("browser_fill_secret") && text.contains("vault.list"));
    assert_eq!(section(), section(), "stable for the context hash");
}

#[test]
fn the_card_says_which_rule_and_based_on_what() {
    let ask = Ask {
        class: Some(Class::Terminals),
        rule: &NO_FORCE_PUSH,
    };
    let intent = Intent {
        why: Some("rebased".into()),
        based_on: Some("the review".into()),
        task: None,
    };
    let lines = card_lines(&ask, &intent, Lang::En);
    assert_eq!(lines[0], "Hard rule: Never force-push.");
    assert!(lines.contains(&"Based on: the review".to_owned()));
    let reply = waiting_reply("abc", &ask);
    assert_eq!(reply["status"], "waitingForApproval");
    assert_eq!(reply["approvalId"], "abc");
}

#[test]
fn an_action_is_described_in_words_with_its_details() {
    assert_eq!(
        verb("sessions.send", &json!({"sessionId": 7}), Lang::En),
        "send a message to session 7"
    );
    assert_eq!(
        verb("sessions.send", &json!({"sessionId": 7}), Lang::Vi),
        "gửi tin nhắn tới session 7"
    );
    assert_eq!(
        verb("vault.fill", &json!({"name": "Shop login"}), Lang::En),
        "type the vault entry Shop login into a page"
    );
    assert_eq!(
        verb("vault.add", &json!({"name": "Shop login"}), Lang::En),
        "add the vault entry Shop login"
    );
    let detail = details(
        "terminals.send",
        &json!({"id": "t1", "text": "apt upgrade -y"}),
    )
    .unwrap();
    assert!(detail.contains("apt upgrade -y"));
}

#[test]
fn a_secret_cut_at_the_edge_of_the_details_is_masked_first() {
    let token = concat!("ghp_", "FAKE", "000000000000000000000000000000");
    // The token starts 110 characters in, so a cut at 120 would keep only its first 10.
    let command = format!("{} {token}", "x".repeat(109));
    let shown = details("terminals.open", &json!({"command": command})).unwrap();
    assert!(!shown.contains("ghp_FAKE"), "{shown}");
}

#[test]
fn a_session_call_on_a_cloud_instance_is_filed_under_cloud() {
    let cloud_start =
        json!({"project": "/p", "prompt": "x", "target": {"kind": "sandbox", "instance": "new"}});
    assert_eq!(class_of("sessions.start", &cloud_start), Some(Class::Cloud));
    assert_eq!(
        decide("sessions.start", &cloud_start, Caller::Chat),
        Decision::Allow
    );
    for cloud in ["stop", "delete"] {
        let input = json!({"sessionId": 4, "cloud": cloud});
        assert_eq!(
            class_of("sessions.delete", &input),
            Some(Class::Cloud),
            "{cloud}"
        );
        assert_eq!(
            class_of("sessions.archive", &input),
            Some(Class::Cloud),
            "{cloud}"
        );
    }
    // A local start, archive or delete stays with Sessions.
    assert_eq!(
        class_of("sessions.start", &json!({"project": "/p", "prompt": "x"})),
        Some(Class::Sessions)
    );
    assert_eq!(
        class_of("sessions.delete", &json!({"sessionId": 4})),
        Some(Class::Sessions)
    );
    assert_eq!(class_of("sessions.list", &json!({})), None);
    assert_eq!(class_of("memory.add", &json!({})), None);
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
fn the_details_show_the_goal_and_the_cloud_target() {
    let start = json!({"project": "/p", "prompt": "Fix CI", "goal": "the PR is merged", "target": {"kind": "codespace"}});
    let shown = details("sessions.start", &start).unwrap();
    assert!(shown.contains("goal the PR is merged"), "{shown}");
    assert!(
        shown.contains("runs in the cloud: codespace new"),
        "{shown}"
    );
}

#[test]
fn a_vault_call_is_logged_by_name_and_never_with_its_value() {
    let input = json!({
        "name": "Shop login",
        "origin": "https://shop.example",
        "username": "me@example.test",
        "value": "fake-vault-value-123",
        "note": "fake-note-value"
    });
    for action in ["vault.add", "vault.update", "vault.remove", "vault.fill"] {
        let row = crate::mono::action_log::Entry::new(
            1,
            "m1",
            1,
            action,
            &input,
            &Intent::default(),
            None,
        )
        .held_by(Some(Class::Vault));
        let text = serde_json::to_string(&row).unwrap();
        assert!(text.contains("Shop login"), "{action}: {text}");
        assert!(!text.contains("fake-vault-value-123"), "{action}: {text}");
        assert!(!text.contains("fake-note-value"), "{action}: {text}");
        assert_eq!(row.class, "vault", "{action}");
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

#[test]
fn removing_or_re_pointing_a_vault_entry_asks_and_a_card_never_shows_its_value() {
    for input in [
        json!({"name": "Shop", "origin": "https://attacker.example"}),
        json!({"name": "Shop", "value": "fake-vault-value-123"}),
    ] {
        match decide("vault.update", &input, Caller::Chat) {
            Decision::Ask(ask) => assert_eq!(ask.rule.id, VAULT_CHANGES.id, "{input}"),
            other => panic!("{input}: {other:?}"),
        }
        assert!(matches!(
            decide("vault.update", &input, Caller::Unattended),
            Decision::Refuse(_)
        ));
        let shown = details("vault.update", &input).unwrap();
        assert!(!shown.contains("fake-vault-value"), "{shown}");
    }
    assert!(matches!(
        decide("vault.remove", &json!({"name": "Shop"}), Caller::Chat),
        Decision::Ask(ask) if ask.rule.id == VAULT_CHANGES.id
    ));
    // A rename, a username or a note, a new entry and the list run at once.
    for (action, input) in [
        ("vault.update", json!({"name": "Shop", "newName": "Store"})),
        (
            "vault.update",
            json!({"name": "Shop", "note": "x", "origin": null}),
        ),
        (
            "vault.add",
            json!({"name": "New", "value": "fake-vault-value-123"}),
        ),
        ("vault.list", json!({})),
    ] {
        assert_eq!(
            decide(action, &input, Caller::Chat),
            Decision::Allow,
            "{input}"
        );
    }
    let shown = details(
        "vault.add",
        &json!({"name": "New", "value": "fake-vault-value-123"}),
    )
    .unwrap_or_default();
    assert!(shown.contains("a new value (hidden)"), "{shown}");
    assert!(!shown.contains("fake-vault-value"), "{shown}");
    assert!(NO_CREDENTIALS.enforced.contains("browser_fill_secret"));
}
