use super::*;

fn write(path: &Path, value: Value) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}

fn hook(command: &str) -> Value {
    serde_json::json!({"type": "command", "command": command, "env": {"SECRET_VALUE": "env-secret-1"}})
}

fn settings(event: &str, matcher: Option<&str>, command: &str) -> Value {
    let mut group = serde_json::json!({"hooks": [hook(command)]});
    if let Some(m) = matcher {
        group["matcher"] = m.into();
    }
    serde_json::json!({"hooks": {event: [group]}})
}

#[test]
fn lists_every_scope_with_event_matcher_and_command() {
    let dir = tempfile::tempdir().unwrap();
    let managed = dir.path().join("managed");
    let account = dir.path().join("account");
    let project = dir.path().join("project");
    write(
        &managed.join("managed-settings.json"),
        settings("PreToolUse", Some("Bash"), "audit.sh"),
    );
    write(
        &managed.join("managed-settings.d/10-extra.json"),
        settings("Stop", None, "extra.sh"),
    );
    write(
        &account.join("settings.json"),
        settings("SessionStart", None, "acct.sh"),
    );
    write(
        &project.join(".claude/settings.json"),
        settings("PostToolUse", Some("Edit|Write"), "fmt.sh"),
    );
    write(
        &project.join(".claude/settings.local.json"),
        settings("Notification", None, "me.sh"),
    );
    let hooks = list_hooks_in(&project, Some(dir.path()), Some(&account), Some(&managed));
    let got: Vec<_> = hooks
        .iter()
        .map(|h| {
            (
                h.scope.as_str(),
                h.event.as_str(),
                h.matcher.as_deref(),
                h.command.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("managed", "PreToolUse", Some("Bash"), "audit.sh"),
            ("managed", "Stop", None, "extra.sh"),
            ("account", "SessionStart", None, "acct.sh"),
            ("project", "PostToolUse", Some("Edit|Write"), "fmt.sh"),
            ("local", "Notification", None, "me.sh"),
        ]
    );
}

#[test]
fn another_accounts_hooks_are_not_listed() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    write(&a.join("settings.json"), settings("Stop", None, "a.sh"));
    write(&b.join("settings.json"), settings("Stop", None, "b.sh"));
    let project = dir.path().join("p");
    std::fs::create_dir_all(&project).unwrap();
    let hooks = list_hooks_in(&project, Some(dir.path()), Some(&b), None);
    assert_eq!(hooks.len(), 1);
    assert_eq!(hooks[0].command, "b.sh");
}

#[test]
fn lists_only_enabled_plugins_hooks() {
    let dir = tempfile::tempdir().unwrap();
    let account = dir.path().join("account");
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let on = dir.path().join("plugins/on");
    let off = dir.path().join("plugins/off");
    write(
        &on.join("hooks/hooks.json"),
        settings("Stop", None, "on.sh"),
    );
    write(
        &off.join("hooks/hooks.json"),
        settings("Stop", None, "off.sh"),
    );
    write(
        &account.join("plugins/installed_plugins.json"),
        serde_json::json!({"plugins": {
            "on@m": [{"scope": "user", "installPath": on}],
            "off@m": [{"scope": "user", "installPath": off}],
        }}),
    );
    write(
        &account.join("settings.json"),
        serde_json::json!({"enabledPlugins": {"off@m": false}}),
    );
    let hooks = list_hooks_in(&project, Some(dir.path()), Some(&account), None);
    let plugin: Vec<_> = hooks.iter().filter(|h| h.scope == "plugin").collect();
    assert_eq!(plugin.len(), 1);
    assert_eq!(plugin[0].command, "on.sh");
    assert_eq!(plugin[0].plugin.as_deref(), Some("on@m"));
}

#[test]
fn never_returns_env_values_and_masks_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let account = dir.path().join("account");
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let command = "API_KEY=abc123 notify --token plainvalue --mode fast curl -H 'Authorization: Bearer abcdef' https://user:pw@example.com/x";
    write(
        &account.join("settings.json"),
        settings("Stop", None, command),
    );
    let hooks = list_hooks_in(&project, Some(dir.path()), Some(&account), None);
    let all = serde_json::to_string(&hooks).unwrap();
    for leak in ["env-secret-1", "abc123", "plainvalue", "abcdef", "pw@"] {
        assert!(!all.contains(leak), "leaked {leak}: {all}");
    }
    assert!(hooks[0].command.contains("--mode fast"));
    assert!(
        !hooks[0].command.contains("API_KEY=abc"),
        "{}",
        hooks[0].command
    );
}

#[test]
fn truncates_long_commands_and_skips_bad_files() {
    let dir = tempfile::tempdir().unwrap();
    let account = dir.path().join("account");
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    write(
        &account.join("settings.json"),
        settings("Stop", None, &"x ".repeat(400)),
    );
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    std::fs::write(project.join(".claude/settings.json"), "{not json").unwrap();
    let hooks = list_hooks_in(&project, Some(dir.path()), Some(&account), None);
    assert_eq!(hooks.len(), 1);
    assert_eq!(hooks[0].command.chars().count(), MAX_COMMAND_CHARS + 1);
    assert!(hooks[0].command.ends_with('…'));
}

#[test]
fn plain_paths_and_words_are_not_masked() {
    assert_eq!(
        mask("/usr/bin/python3 ./scripts/run.py --verbose"),
        "/usr/bin/python3 ./scripts/run.py --verbose"
    );
}
