//! What an "Allow for this session" answer may send back to Claude Code.
use serde_json::{json, Value};
use std::path::Path;

/// The tools whose own approval may turn on accepted edits.
const FILE_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];

/// The part of a permission request's `permission_suggestions` that an "Allow for this session"
/// answer sends back. Returned unchanged, shell and web fetch suggestions name `localSettings`,
/// which Claude Code writes to the project's `.claude/settings.local.json` for every later
/// session.
///
/// Only what the card shows is granted: allow rules, and accepted edits when the tool asking is
/// a file editing tool, each with `destination: "session"`. Directories, updates that replace
/// or remove, unknown types and malformed entries are dropped. A request that reaches outside
/// `cwd` would be asked again without its directory, so nothing of it is remembered. An empty
/// result means the request can only be allowed once.
pub(super) fn session_updates(request: &Value, cwd: &Path) -> Vec<Value> {
    let Some(suggestions) = request["permission_suggestions"].as_array() else {
        return Vec::new();
    };
    let reaches_outside = suggestions
        .iter()
        .filter(|update| update["type"] == "addDirectories")
        .any(|update| {
            !update["directories"].as_array().is_some_and(|list| {
                list.iter()
                    .all(|dir| dir.as_str().is_some_and(|dir| inside(dir, cwd)))
            })
        });
    if reaches_outside {
        return Vec::new();
    }
    let edits = request["tool_name"]
        .as_str()
        .is_some_and(|tool| FILE_TOOLS.contains(&tool));
    suggestions
        .iter()
        .filter_map(|update| {
            let mut update = update.clone();
            match update["type"].as_str() {
                Some("addRules") if update["behavior"] == "allow" => {
                    let rules = update["rules"].as_array_mut()?;
                    rules.retain(well_formed);
                    if rules.is_empty() {
                        return None;
                    }
                }
                // The only mode Claude suggests for an approval; a wider one is never taken.
                Some("setMode") if edits && update["mode"] == "acceptEdits" => {}
                _ => return None,
            }
            update["destination"] = json!("session");
            Some(update)
        })
        .collect()
}

/// A tool name, with content that is either absent or text. Anything else could be read as a
/// rule for the whole tool.
fn well_formed(rule: &Value) -> bool {
    let filled = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty());
    filled(&rule["toolName"]) && rule.get("ruleContent").is_none_or(filled)
}

/// Claude names resolved paths, so a `cwd` reached through a link is resolved too.
fn inside(dir: &str, cwd: &Path) -> bool {
    let dir = Path::new(dir);
    dir.starts_with(cwd)
        || matches!(
            (dir.canonicalize(), cwd.canonicalize()),
            (Ok(dir), Ok(cwd)) if dir.starts_with(&cwd)
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(destination: &str) -> Value {
        json!({"type":"addRules","behavior":"allow","destination":destination,
               "rules":[{"toolName":"Bash","ruleContent":"touch probe.txt"}]})
    }
    fn updates(tool: &str, suggestions: Value, cwd: &Path) -> Vec<Value> {
        session_updates(
            &json!({"tool_name":tool,"permission_suggestions":suggestions}),
            cwd,
        )
    }
    fn accept_edits(destination: &str) -> Value {
        json!({"type":"setMode","mode":"acceptEdits","destination":destination})
    }

    #[test]
    fn every_destination_becomes_session() {
        let mut missing = rules("session");
        missing.as_object_mut().unwrap().remove("destination");
        let mut suggestions: Vec<Value> = [
            "localSettings",
            "projectSettings",
            "userSettings",
            "session",
            "cliArg",
            "somethingNew",
        ]
        .map(rules)
        .into();
        suggestions.push(missing);
        let count = suggestions.len();
        let updates = updates("Bash", Value::Array(suggestions), Path::new("/work"));
        assert_eq!(updates, vec![rules("session"); count]);
    }

    #[test]
    fn only_a_file_editing_tool_turns_on_accepted_edits() {
        let dir = tempfile::tempdir().unwrap();
        // What Claude Code suggests for `touch probe.txt`.
        let suggestions = json!([
            rules("localSettings"),
            {"type":"addDirectories","directories":[dir.path()],"destination":"session"},
            accept_edits("session"),
        ]);
        for tool in ["Bash", "PowerShell", "WebFetch", "Read", ""] {
            assert_eq!(
                updates(tool, suggestions.clone(), dir.path()),
                vec![rules("session")],
                "{tool}"
            );
        }
        for tool in FILE_TOOLS {
            assert_eq!(
                updates(tool, json!([accept_edits("userSettings")]), dir.path()),
                vec![accept_edits("session")],
                "{tool}"
            );
        }
    }

    #[test]
    fn a_request_reaching_outside_the_folder_is_not_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let cwd = dir.path().join("sub");
        std::fs::create_dir(&cwd).unwrap();
        for outside in [other.path(), dir.path()] {
            let suggestions = json!([
                rules("localSettings"),
                {"type":"addDirectories","directories":[outside],"destination":"session"},
                accept_edits("session"),
            ]);
            assert!(
                updates("Write", suggestions, &cwd).is_empty(),
                "{outside:?}"
            );
        }
        for malformed in [json!(null), json!([1]), json!("/work")] {
            let suggestions = json!([
                rules("localSettings"),
                {"type":"addDirectories","directories":malformed},
            ]);
            assert!(updates("Bash", suggestions, &cwd).is_empty());
        }
    }

    #[test]
    fn a_rule_with_content_that_is_not_text_is_dropped() {
        for content in [
            json!(5),
            json!(null),
            json!(""),
            json!(["ls"]),
            json!({}),
            json!(true),
        ] {
            let bad = json!({"toolName":"Bash","ruleContent":content});
            let alone = json!([{"type":"addRules","behavior":"allow","rules":[bad.clone()]}]);
            assert!(
                updates("Bash", alone, Path::new("/work")).is_empty(),
                "{content}"
            );
            let mixed = json!([{"type":"addRules","behavior":"allow",
                "rules":[bad, {"toolName":"Bash","ruleContent":"ls"}]}]);
            assert_eq!(
                updates("Bash", mixed, Path::new("/work"))[0]["rules"],
                json!([{"toolName":"Bash","ruleContent":"ls"}])
            );
        }
    }

    #[test]
    fn anything_else_is_dropped() {
        let rule = json!([{"toolName":"Bash"}]);
        let suggestions = json!([
            {"type":"replaceRules","behavior":"allow","rules":rule,"destination":"session"},
            {"type":"removeRules","behavior":"allow","rules":rule,"destination":"session"},
            {"type":"removeDirectories","directories":["/work"],"destination":"session"},
            {"type":"addRules","behavior":"deny","rules":rule},
            {"type":"addRules","behavior":"ask","rules":rule},
            {"type":"addRules","behavior":"allow","rules":[]},
            {"type":"addRules","behavior":"allow","rules":[{"ruleContent":"ls"}]},
            {"type":"addRules","behavior":"allow"},
            {"type":"setMode","mode":"bypassPermissions","destination":"session"},
            {"type":"setMode"},
            {"type":"somethingNew","destination":"session"},
            {"destination":"session"},
            "addRules",
            null,
        ]);
        assert!(updates("Edit", suggestions, Path::new("/work")).is_empty());
    }

    #[test]
    fn no_list_means_no_updates() {
        for value in [json!(null), json!({}), json!([])] {
            assert!(updates("Bash", value, Path::new("/work")).is_empty());
        }
    }
}
