//! What an "Allow for this session" answer may send back to Claude Code.
use serde_json::{json, Value};

/// Claude's `permission_suggestions`, limited to what lasts no longer than the running
/// process. Returned unchanged, shell and web fetch suggestions name `localSettings`, which
/// Claude Code writes to the project's `.claude/settings.local.json` for every later session.
///
/// Only updates that grant something are kept, each with `destination: "session"`. Updates
/// that replace or remove, unknown types and malformed entries are dropped. An empty result
/// means the request can only be allowed once.
pub(super) fn session_updates(suggestions: Option<&Value>) -> Vec<Value> {
    let filled = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty());
    let all = |v: &Value, ok: &dyn Fn(&Value) -> bool| {
        v.as_array()
            .is_some_and(|list| !list.is_empty() && list.iter().all(ok))
    };
    suggestions
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|update| match update["type"].as_str() {
            Some("addRules") => {
                update["behavior"] == "allow"
                    && all(&update["rules"], &|rule| filled(&rule["toolName"]))
            }
            Some("addDirectories") => all(&update["directories"], &filled),
            // The only mode Claude suggests for an approval; a wider one is never taken.
            Some("setMode") => update["mode"] == "acceptEdits",
            _ => false,
        })
        .map(|update| {
            let mut update = update.clone();
            update["destination"] = json!("session");
            update
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(destination: &str) -> Value {
        json!({"type":"addRules","behavior":"allow","destination":destination,
               "rules":[{"toolName":"Bash","ruleContent":"touch probe.txt"}]})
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
        let updates = session_updates(Some(&Value::Array(suggestions)));
        assert_eq!(updates, vec![rules("session"); count]);
    }

    #[test]
    fn directories_and_accept_edits_are_kept() {
        let suggestions = json!([
            {"type":"addDirectories","directories":["/work"],"destination":"localSettings"},
            {"type":"setMode","mode":"acceptEdits","destination":"userSettings"},
        ]);
        assert_eq!(
            session_updates(Some(&suggestions)),
            vec![
                json!({"type":"addDirectories","directories":["/work"],"destination":"session"}),
                json!({"type":"setMode","mode":"acceptEdits","destination":"session"}),
            ]
        );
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
            {"type":"addDirectories","directories":[]},
            {"type":"addDirectories","directories":[""]},
            {"type":"setMode","mode":"bypassPermissions","destination":"session"},
            {"type":"setMode"},
            {"type":"somethingNew","destination":"session"},
            {"destination":"session"},
            "addRules",
            null,
        ]);
        assert!(session_updates(Some(&suggestions)).is_empty());
    }

    #[test]
    fn no_list_means_no_updates() {
        for value in [None, Some(json!(null)), Some(json!({})), Some(json!([]))] {
            assert!(session_updates(value.as_ref()).is_empty(), "{value:?}");
        }
    }
}
