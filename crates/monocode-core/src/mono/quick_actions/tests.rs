use super::*;
use crate::mono::autonomy::{Class, Level, TaskCategory};

fn autonomy() -> Autonomy {
    Autonomy {
        level: Level::Act,
        tasks: vec![
            TaskCategory {
                name: "Review fixes".into(),
                level: Level::Act,
            },
            TaskCategory {
                name: "VPS upgrades".into(),
                level: Level::Propose,
            },
        ],
        ..Autonomy::default()
    }
}

#[test]
fn an_action_needs_a_short_name_a_prompt_and_a_category_the_mono_has() {
    let a = autonomy();
    assert_eq!(
        check(
            "  Review   PRs ",
            " Look at open PRs ",
            Some("vps UPGRADES"),
            &a
        )
        .unwrap(),
        (
            "Review PRs".to_owned(),
            "Look at open PRs".to_owned(),
            Some("VPS upgrades".to_owned())
        )
    );
    assert_eq!(
        check("Digest", "Summarize", Some("  "), &a).unwrap().2,
        None
    );
    assert!(check("", "x", None, &a).is_err());
    assert!(check(&"n".repeat(NAME_MAX + 1), "x", None, &a).is_err());
    assert!(check("Name", "  ", None, &a).is_err());
    assert!(check("Name", &"p".repeat(PROMPT_MAX + 1), None, &a).is_err());
    assert!(check("Name", "x", Some("Deploys"), &a)
        .unwrap_err()
        .contains("no task category"));
}

#[test]
fn the_category_caps_the_turn_and_a_removed_one_refuses_the_run() {
    let a = autonomy();
    let mut action = new("Upgrade".into(), "Upgrade the VPS".into(), None);
    assert!(action.id.starts_with("qa"));
    assert_eq!(cap(&action, &a), Ok(None));
    action.category = Some("VPS upgrades".into());
    assert_eq!(cap(&action, &a), Ok(Some(Level::Propose)));
    action.category = Some("Gone".into());
    assert!(cap(&action, &a).unwrap_err().contains("was removed"));
}

#[test]
fn capping_only_lowers_every_class_and_keeps_the_categories() {
    let mut a = autonomy();
    a.classes.insert(Class::Terminals, Level::Observe);
    let c = capped(&a, Level::Propose);
    assert_eq!(c.level, Level::Propose);
    for class in Class::ALL {
        assert!(c.class_level(class) <= Level::Propose);
        assert!(c.class_level(class) <= a.class_level(class));
    }
    assert_eq!(c.class_level(Class::Terminals), Level::Observe);
    assert_eq!(c.tasks, a.tasks);
    // A cap at Act changes nothing anyone could notice.
    let same = capped(&a, Level::Act);
    for class in Class::ALL {
        assert_eq!(same.class_level(class), a.class_level(class));
    }
}

#[test]
fn the_prompt_is_expanded_and_the_message_names_the_cap() {
    let action = QuickAction {
        id: "qa1".into(),
        name: "Upgrade".into(),
        prompt: "On {{date}} at {{time}}, {{mono}}: upgrade {{other}}".into(),
        category: Some("VPS upgrades".into()),
    };
    let prompt = expand(&action.prompt, "Ops", "2026-01-02", "09:30");
    assert_eq!(prompt, "On 2026-01-02 at 09:30, Ops: upgrade {{other}}");
    let text = message(&action, &prompt, Some(Level::Propose));
    assert!(text.starts_with("[Action: Upgrade] Autonomy for this turn: Propose (VPS upgrades)."));
    assert!(text.ends_with("\n\nOn 2026-01-02 at 09:30, Ops: upgrade {{other}}"));
    let plain = QuickAction {
        category: None,
        ..action
    };
    assert_eq!(message(&plain, "Go", None), "[Action: Upgrade]\n\nGo");
}

#[test]
fn a_device_sees_each_action_with_its_level() {
    let a = autonomy();
    let actions = vec![
        QuickAction {
            id: "qa1".into(),
            name: "Upgrade".into(),
            prompt: "Upgrade".into(),
            category: Some("VPS upgrades".into()),
        },
        QuickAction {
            id: "qa2".into(),
            name: "Digest".into(),
            prompt: "Summarize".into(),
            category: Some("Gone".into()),
        },
    ];
    let remote = to_remote(&actions, &a);
    assert_eq!(remote[0]["level"], "propose");
    assert_eq!(remote[0]["levelLabel"], "Propose");
    assert!(remote[0]["unavailable"].is_null());
    assert!(remote[1]["level"].is_null());
    assert!(remote[1]["unavailable"]
        .as_str()
        .unwrap()
        .contains("was removed"));
}

#[test]
fn a_mono_saved_without_actions_reads_and_saves_without_them() {
    let mono: crate::mono::Mono = serde_json::from_value(json!({"id":"m1","name":"Ops"})).unwrap();
    assert!(mono.quick_actions.is_empty());
    let saved = serde_json::to_value(&mono).unwrap();
    assert!(saved.get("quickActions").is_none());
    assert!(saved.get("quickTurns").is_none());
    // A turn round-trips, so its cap survives a restart.
    let mut mono = mono;
    mono.quick_turns.push(Turn {
        message: "m1".into(),
        category: "VPS upgrades".into(),
        level: Level::Propose,
    });
    let back: crate::mono::Mono =
        serde_json::from_value(serde_json::to_value(&mono).unwrap()).unwrap();
    assert_eq!(back.quick_turns, mono.quick_turns);
}
