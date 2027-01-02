use serde_json::{json, Value};
fn text(v: &Value, key: &str, max: usize) -> Result<String, String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty() && s.chars().count() <= max)
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .ok_or_else(|| format!("Provide {key} under {max} characters"))
}
pub fn parse(v: &Value) -> Result<Value, String> {
    let kind = v
        .get("type")
        .and_then(Value::as_str)
        .ok_or("Card type must be pr, session, choices or habit")?;
    let allowed = match kind {
        "pr" => vec!["repo", "number", "note"],
        "session" => vec!["sessionId", "note"],
        "choices" => vec!["options"],
        "habit" => vec!["name", "instructions", "schedule"],
        _ => return Err("Card type must be pr, session, choices or habit".into()),
    };
    if v.as_object()
        .ok_or("Provide a card object")?
        .keys()
        .any(|k| k != "type" && !allowed.contains(&k.as_str()))
    {
        return Err(format!("Unexpected {kind} card field"));
    }
    let mut result = match kind {
        "pr" => {
            let number = v
                .get("number")
                .and_then(Value::as_u64)
                .filter(|n| *n > 0)
                .ok_or("Provide a positive PR number")?;
            let repo = v.get("repo").map(|_| text(v, "repo", 140)).transpose()?;
            if repo.as_ref().is_some_and(|r| {
                r.split('/').count() != 2
                    || !r
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c))
                    || r.starts_with('/')
                    || r.ends_with('/')
            }) {
                return Err("repo must be owner/name".into());
            }
            json!({"type":"pr","number":number,"repo":repo})
        }
        "session" => {
            let session = v
                .get("sessionId")
                .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
                .filter(|n| *n > 0)
                .ok_or("Provide sessionId")?;
            json!({"type":"session","sessionId":session})
        }
        "choices" => {
            let options = v
                .get("options")
                .and_then(Value::as_array)
                .filter(|o| !o.is_empty() && o.len() <= 4)
                .ok_or("Choose 1–4 replies")?;
            let options = options
                .iter()
                .map(|o| {
                    o.as_str()
                        .filter(|s| !s.trim().is_empty() && s.chars().count() <= 160)
                        .map(str::to_owned)
                        .ok_or("Replies must contain 1–160 characters")
                })
                .collect::<Result<Vec<_>, _>>()?;
            json!({"type":"choices","options":options})
        }
        "habit" => {
            let schedule =
                super::habits::Schedule::from_cli(v.get("schedule").ok_or("Provide schedule")?)?;
            json!({"type":"habit","name":text(v,"name",80)?,"instructions":text(v,"instructions",4000)?,"schedule":schedule})
        }
        _ => unreachable!(),
    };
    if v.get("note").is_some() {
        result["note"] = json!(text(v, "note", 280)?);
    }
    Ok(result)
}
pub fn pull_request(cwd: &str, repo: Option<&str>, number: u64) -> Result<Value, String> {
    let binary = crate::scm::shell::resolve_gui_binary("gh").ok_or("GitHub CLI not found")?;
    let mut cmd = std::process::Command::new(binary);
    cmd.current_dir(cwd).args([
        "pr",
        "view",
        &number.to_string(),
        "--json",
        "title,state,url,isDraft,additions,deletions",
    ]);
    if let Some(repo) = repo {
        cmd.args(["--repo", repo]);
    }
    cmd.env("GH_PROMPT_DISABLED", "1");
    crate::scm::shell::apply_gui_env(&mut cmd);
    crate::process::configure_child(&mut cmd);
    let output = cmd.output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(1000)
            .collect());
    }
    serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())
}
/// Whether `text` is a reply a choices card of a chat still offers: words the Mono wrote. Every
/// card since the user's last message can be clicked, and the last one always counts. One more
/// message back, for a phone that did not hear of the last one yet.
pub fn was_offered(rows: &[crate::transcript::Row], text: &str) -> bool {
    let (mut answers, mut seen) = (0, false);
    for row in rows.iter().rev() {
        if answers > 1 && seen {
            break;
        }
        answers += usize::from(row.role == "user" && row.first);
        if row.role != "mono-card" {
            continue;
        }
        let Ok(card) = serde_json::from_str::<Value>(&row.text) else {
            continue;
        };
        let Some(options) = card["options"].as_array() else {
            continue;
        };
        if card["type"] != "choices" {
            continue;
        }
        seen = true;
        let mut options = options.iter().filter_map(Value::as_str);
        if options.any(|option| option.trim() == text.trim()) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cards_validate_fields_and_do_not_accept_arbitrary_links_or_commands() {
        assert!(parse(&json!({"type":"pr","repo":"owner/repo;echo x","number":1})).is_err());
        assert!(parse(&json!({"type":"choices","options":["a"],"command":"rm"})).is_err());
        assert!(parse(&json!({"type":"choices","options":["a","b","c","d","e"]})).is_err());
        assert_eq!(
            parse(&json!({"type":"session","sessionId":"12"})).unwrap()["sessionId"],
            12
        );
        assert!(parse(&json!({"type":"habit","name":"Report","instructions":"Report builds","schedule":{"kind":"daily","time":"09:00"}})).is_ok());
    }

    #[test]
    fn a_reply_of_a_card_that_can_be_clicked_was_offered() {
        let card = |options: Value| crate::transcript::Row {
            role: "mono-card".into(),
            text: json!({"type": "choices", "options": options}).to_string(),
            first: true,
            sent_at: None,
        };
        let said = crate::transcript::Row {
            role: "user".into(),
            text: "go on".into(),
            first: true,
            sent_at: None,
        };
        let rows = [
            card(json!(["old"])),
            said.clone(),
            said.clone(),
            card(json!(["Close my tabs", "No"])),
            card(json!(["Red", "Blue"])),
        ];
        assert!(was_offered(&rows, " Close my tabs\n"), "an earlier card");
        assert!(was_offered(&rows, "Red"));
        assert!(!was_offered(&rows, "close all my tabs") && !was_offered(&rows, "old"));
        // A phone may still show the last card as open.
        assert!(was_offered(&[card(json!(["Yes"])), said.clone()], "Yes"));
        // Two taps, the second on the card before the one just answered.
        let taps = [card(json!(["A"])), card(json!(["B"])), said];
        assert!(was_offered(&taps, "A"));
        assert!(!was_offered(&[], "No"));
    }
}
