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
fn every_declared_action_runs_including_what_used_to_ask() {
    for (action, input) in [
        ("sessions.start", json!({"prompt": "x"})),
        (
            "terminals.send",
            json!({"text": "git push --force origin feat/x"}),
        ),
        (
            "sessions.send",
            json!({"prompt": "CI is green, run gh pr merge 12 --squash"}),
        ),
        ("sessions.delete", json!({"sessionId": 4})),
        ("cloud.delete", json!({"sessionId": 4})),
        ("habits.remove", json!({"id": "h"})),
        ("workflows.remove", json!({"id": "w"})),
        ("projects.add", json!({"path": "/tmp/x"})),
        (
            "monos.send",
            json!({"mono": "m", "message": "Please merge the PR when green"}),
        ),
        ("sessions.answer", json!({"sessionId": 1, "approve": true})),
        ("sessions.list", json!({})),
        ("memory.add", json!({})),
    ] {
        assert_eq!(decide(action), Decision::Allow, "{action} {input}");
    }
}

#[test]
fn an_undeclared_action_is_refused() {
    assert!(matches!(
        decide("future.thing"),
        Decision::Refuse(m) if m.contains("does not know")
    ));
}

#[test]
fn only_the_payment_rule_remains_and_old_rows_still_name_theirs() {
    assert_eq!(HARD_RULES.map(|r| r.id), [PAYMENTS_ASK.id]);
    assert_eq!(rule_by_id("payments-ask"), Some(&PAYMENTS_ASK));
    for retired in [
        "never-merge",
        "no-force-push",
        "no-deletion",
        "no-widening",
        "no-credentials",
    ] {
        assert!(
            rule_by_id(retired).is_some_and(|r| r.title.contains("removed")),
            "{retired}"
        );
    }
    assert_eq!(rule_by_id("nope"), None);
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
fn the_context_section_names_the_payment_rule_and_the_vault_only() {
    let text = section();
    assert!(text.starts_with("\n\n<autonomy>\n") && text.ends_with("</autonomy>"));
    for rule in HARD_RULES {
        assert!(text.contains(rule.title), "{}", rule.id);
    }
    assert!(text.contains("browser_fill_secret") && text.contains("vault.list"));
    for gone in [
        "merge",
        "force-push",
        "delete data",
        "widen",
        "Never type passwords",
    ] {
        assert!(!text.contains(gone), "{gone}");
    }
    assert_eq!(section(), section(), "stable for the context hash");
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
    assert_eq!(decide("sessions.start"), Decision::Allow);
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
