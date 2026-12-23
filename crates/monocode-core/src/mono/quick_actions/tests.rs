use super::*;

#[test]
fn an_action_needs_a_short_name_and_a_prompt() {
    assert_eq!(
        check("  Review   PRs ", " Look at open PRs ").unwrap(),
        ("Review PRs".to_owned(), "Look at open PRs".to_owned())
    );
    assert!(check("", "x").is_err());
    assert!(check(&"n".repeat(NAME_MAX + 1), "x").is_err());
    assert!(check("Name", "  ").is_err());
    assert!(check("Name", &"p".repeat(PROMPT_MAX + 1)).is_err());
    assert!(new("Upgrade".into(), "Upgrade the VPS".into())
        .id
        .starts_with("qa"));
}

#[test]
fn the_prompt_is_expanded_and_the_message_names_the_action() {
    let action = QuickAction {
        id: "qa1".into(),
        name: "Upgrade".into(),
        prompt: "On {{date}} at {{time}}, {{mono}}: upgrade {{other}}".into(),
    };
    let prompt = expand(&action.prompt, "Ops", "2026-01-02", "09:30");
    assert_eq!(prompt, "On 2026-01-02 at 09:30, Ops: upgrade {{other}}");
    assert_eq!(
        message(&action, &prompt),
        "[Action: Upgrade]\n\nOn 2026-01-02 at 09:30, Ops: upgrade {{other}}"
    );
}

#[test]
fn a_device_sees_each_action() {
    let actions = vec![QuickAction {
        id: "qa1".into(),
        name: "Upgrade".into(),
        prompt: "Upgrade".into(),
    }];
    assert_eq!(
        to_remote(&actions),
        json!([{"id": "qa1", "name": "Upgrade", "prompt": "Upgrade"}])
    );
}

#[test]
fn a_mono_saved_without_actions_reads_and_saves_without_them() {
    let mono: crate::mono::Mono = serde_json::from_value(json!({"id":"m1","name":"Ops"})).unwrap();
    assert!(mono.quick_actions.is_empty());
    let saved = serde_json::to_value(&mono).unwrap();
    assert!(saved.get("quickActions").is_none());
}
