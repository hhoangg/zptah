//! A session a Mono started that waits on the user: a question (Claude's AskUserQuestion and the
//! like), a permission prompt or a plan approval. The Mono hears of it once per pending request,
//! may answer it with `sessions.answer`, and the user is told when it stays unanswered.
//!
//! Everything here is pure so the GPUI host only collects what each conversation waits on and
//! applies the answer through the card's own path.
use crate::agent::{Approval, Question};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// How long a request may wait for the Mono before the user is told on the desktop and on their
/// Control devices.
pub const ESCALATE_AFTER_MS: u64 = 15 * 60_000;
/// The longest typed answer `sessions.answer` passes on.
pub const TEXT_MAX: usize = 4000;
/// When a Mono answers for the user and when it asks: shared by `app help` and its standing rules.
pub const RULE: &str = "A session you started that stops to ask (a question card or a permission prompt) is reported to you once as \"[Session needs input]\" with the question, its options and whether free text is allowed. Answer routine technical choices inside the delegated task yourself with sessions.answer (for example merge main into the branch, or the recommended option when it matches the task and your soul). Ask the user in your chat instead when the choice touches their standing rules (force push, merge, deleting data, money, secrets, posting outside), is outside the task or is unclear. Never approve a permission prompt that widens access beyond what the user allowed. A request unanswered for 15 minutes is shown to the user.";
/// The label of a Mono's notice, as completion reports lead with theirs.
pub const LABEL: &str = "[Session needs input]";

pub const NOTHING_PENDING: &str =
    "Nothing in this session is waiting for an answer (it may have been answered already)";
pub const NOT_OWNED: &str = "sessions.answer only answers sessions this Mono started";
pub const UNATTENDED: &str =
    "A habit run or heartbeat cannot answer a session's question; the Mono's chat does";

/// What a session waits on: the request in front, which is the one the UI shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    Question(Question),
    Approval(Approval),
}

impl Pending {
    /// The provider's request id: a new id is a new question, which notifies again.
    pub fn id(&self) -> &str {
        match self {
            Pending::Question(q) => &q.id,
            Pending::Approval(a) => &a.id,
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Pending::Question(_) => "question",
            Pending::Approval(_) => "permission",
        }
    }
    /// One line for sessions.list / sessions.read and the user's notice.
    pub fn summary(&self) -> String {
        let text = match self {
            Pending::Question(q) => q
                .items
                .first()
                .map(|item| item.prompt.trim())
                .filter(|p| !p.is_empty())
                .unwrap_or(q.title.trim())
                .to_owned(),
            Pending::Approval(a) => a.title.trim().to_owned(),
        };
        crate::response::limit(&text, 200)
    }
    /// What `sessions.list` / `sessions.read` show.
    pub fn api_value(&self) -> Value {
        json!({"kind": self.kind(), "summary": self.summary()})
    }
}

/// The message the owning Mono receives, as its own turn.
pub fn message(session: i64, title: &str, pending: &Pending) -> String {
    let title = super::chief::neutralize_chief_header(title);
    let mut out = format!("{LABEL} {title} ({session})\n");
    match pending {
        Pending::Question(q) => {
            out.push_str("The session asks a question and waits for an answer.\n");
            if !q.title.trim().is_empty() {
                out.push_str(&format!("Title: {}\n", q.title.trim()));
            }
            for (ix, item) in q.items.iter().enumerate() {
                if q.items.len() > 1 {
                    out.push_str(&format!("\nQuestion {}: ", ix + 1));
                } else {
                    out.push_str("\nQuestion: ");
                }
                out.push_str(&super::chief::neutralize_chief_header(item.prompt.trim()));
                out.push('\n');
                for (oi, option) in item.options.iter().enumerate() {
                    out.push_str(&format!("  {}. {}", oi + 1, option.label));
                    if !option.description.trim().is_empty() {
                        out.push_str(&format!(" - {}", option.description.trim()));
                    }
                    out.push('\n');
                }
                out.push_str(&format!(
                    "  {}; free text {}.\n",
                    if item.multiple {
                        "Several options may be chosen"
                    } else {
                        "Choose one option"
                    },
                    if item.allow_custom {
                        "allowed"
                    } else {
                        "not allowed"
                    }
                ));
            }
            let shape = if q.items.len() > 1 {
                "answers:[{choice?,text?}, one per question in order]"
            } else {
                "choice (option number or label), text (free text)"
            };
            out.push_str(&format!(
                "\nAnswer with sessions.answer {{sessionId:{session}, {shape}}} or skip:true. Answer routine choices inside the delegated task yourself; ask the user when it touches their standing rules, is outside the task or is unclear."
            ));
        }
        Pending::Approval(a) => {
            out.push_str("The session asks for permission and waits.\n");
            out.push_str(&format!("Asked: {}\n", a.title.trim()));
            if !a.detail.trim().is_empty() {
                out.push_str(&format!(
                    "Detail:\n{}\n",
                    crate::response::limit(a.detail.trim(), 4000)
                ));
            }
            out.push_str(&format!(
                "\nAnswer with sessions.answer {{sessionId:{session}, approve:true}} (allow once) or approve:false (deny). Never approve what widens access beyond what the user allowed; ask the user when unsure."
            ));
        }
    }
    out
}

/// What `sessions.answer` does to the pending request.
#[derive(Clone, Debug, PartialEq)]
pub enum Resolved {
    /// The card's answers, one list per item; `None` skips the question.
    Answers(Option<Vec<Vec<String>>>),
    /// Allow once (true) or deny (false).
    Approve(bool),
}

/// The shape check `app api` runs before anything else.
pub fn validate_input(input: &Value) -> Result<(), String> {
    for key in ["skip", "approve"] {
        if input.get(key).is_some_and(|v| !v.is_boolean()) {
            return Err(format!("{key} must be true or false"));
        }
    }
    if input.get("text").is_some_and(|text| !text.is_string()) {
        return Err("text must be text".into());
    }
    if let Some(choice) = input.get("choice") {
        check_choice(choice)?;
    }
    if let Some(answers) = input.get("answers") {
        let list = answers
            .as_array()
            .ok_or("answers must be a list of {choice?,text?}")?;
        for answer in list {
            let fields = answer
                .as_object()
                .ok_or("answers must be a list of {choice?,text?}")?;
            for (key, value) in fields {
                match key.as_str() {
                    "choice" => check_choice(value)?,
                    "text" if value.is_string() => {}
                    "text" => return Err("text must be text".into()),
                    _ => return Err(format!("answers do not take {key}")),
                }
            }
        }
    }
    let given = ["choice", "text", "answers", "skip", "approve"]
        .iter()
        .filter(|key| input.get(**key).is_some())
        .count();
    if given == 0 {
        return Err("Pass choice, text, answers, skip or approve".into());
    }
    let skip = input.get("skip").is_some();
    let approve = input.get("approve").is_some();
    if (skip || approve) && given > 1 {
        return Err("skip and approve go alone".into());
    }
    if input.get("answers").is_some()
        && (input.get("choice").is_some() || input.get("text").is_some())
    {
        return Err("Pass either answers or choice/text".into());
    }
    Ok(())
}

fn check_choice(choice: &Value) -> Result<(), String> {
    let one = |v: &Value| v.is_string() || v.as_u64().is_some();
    if one(choice)
        || choice
            .as_array()
            .is_some_and(|l| !l.is_empty() && l.iter().all(one))
    {
        Ok(())
    } else {
        Err("choice must be an option number (1-based), its label, or a list of them".into())
    }
}

/// Turns `sessions.answer` input into what the UI would send, refusing anything the card would
/// not accept.
pub fn resolve(pending: &Pending, input: &Value) -> Result<Resolved, String> {
    validate_input(input)?;
    match pending {
        Pending::Approval(a) => {
            let Some(approve) = input.get("approve").and_then(Value::as_bool) else {
                return Err(
                    "The session waits on a permission prompt: pass approve:true or approve:false"
                        .into(),
                );
            };
            if approve && !a.can_allow_once {
                return Err("This permission can only be allowed for good, which widens access; only the user can allow it in the app".into());
            }
            Ok(Resolved::Approve(approve))
        }
        Pending::Question(q) => {
            if input.get("approve").is_some() {
                return Err("The session waits on a question, not a permission prompt: pass choice, text, answers or skip".into());
            }
            if input["skip"] == true {
                return Ok(Resolved::Answers(None));
            }
            if input["skip"] == false {
                return Err("Pass choice, text or answers to answer, or skip:true".into());
            }
            let per_item: Vec<Value> = match input.get("answers") {
                Some(list) => list.as_array().cloned().unwrap_or_default(),
                None => {
                    let mut one = serde_json::Map::new();
                    for key in ["choice", "text"] {
                        if let Some(v) = input.get(key) {
                            one.insert(key.into(), v.clone());
                        }
                    }
                    vec![Value::Object(one)]
                }
            };
            if per_item.len() != q.items.len() {
                return Err(format!(
                    "The question has {} part(s); pass answers with one entry each",
                    q.items.len()
                ));
            }
            let mut answers = Vec::new();
            for (ix, (item, given)) in q.items.iter().zip(&per_item).enumerate() {
                let part = if q.items.len() > 1 {
                    format!("question {}: ", ix + 1)
                } else {
                    String::new()
                };
                let mut chosen: Vec<String> = Vec::new();
                let choices: Vec<Value> = match given.get("choice") {
                    Some(Value::Array(list)) => list.clone(),
                    Some(v) => vec![v.clone()],
                    None => Vec::new(),
                };
                if choices.len() > 1 && !item.multiple {
                    return Err(format!("{part}choose only one option"));
                }
                for choice in &choices {
                    let option = match choice {
                        Value::Number(n) => n
                            .as_u64()
                            .filter(|n| *n >= 1)
                            .and_then(|n| item.options.get(n as usize - 1)),
                        Value::String(label) => item
                            .options
                            .iter()
                            .find(|o| o.label.trim().eq_ignore_ascii_case(label.trim())),
                        _ => None,
                    }
                    .ok_or_else(|| format!("{part}{choice} is not one of the options"))?;
                    if !chosen.contains(&option.label) {
                        chosen.push(option.label.clone());
                    }
                }
                if let Some(text) = given.get("text").and_then(Value::as_str) {
                    let text = text.trim();
                    if text.is_empty() || text.len() > TEXT_MAX {
                        return Err(format!("{part}text must be 1 to {TEXT_MAX} bytes"));
                    }
                    if !item.allow_custom {
                        return Err(format!("{part}this question takes no free text"));
                    }
                    // As the card: a typed answer replaces a single choice.
                    if !item.multiple {
                        chosen.clear();
                    }
                    chosen.push(text.to_owned());
                }
                if chosen.is_empty() {
                    return Err(format!("{part}pass a choice or text"));
                }
                answers.push(chosen);
            }
            Ok(Resolved::Answers(Some(answers)))
        }
    }
}

/// One session a Mono started that waits now.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    pub mono: String,
    pub session: i64,
    pub request: String,
}

/// What the host must do after looking at the waiting sessions.
#[derive(Debug, Default, PartialEq)]
pub struct Due {
    /// Tell the Mono: a request it has not heard of.
    pub notify: Vec<Waiting>,
    /// Tell the user: a request that has waited `ESCALATE_AFTER_MS`.
    pub escalate: Vec<Waiting>,
}

/// Remembers which requests were reported, so each is told once, and when each was first seen.
#[derive(Debug, Default)]
pub struct Tracker {
    seen: HashMap<(i64, String), Seen>,
}
#[derive(Debug)]
struct Seen {
    since: u64,
    escalated: bool,
}

impl Tracker {
    /// `now` is the clock in ms; `waiting` every request pending now. A request that is no longer
    /// pending is forgotten, so a new one, even with the same id later, notifies again.
    pub fn observe(&mut self, now: u64, waiting: &[Waiting]) -> Due {
        let current: HashSet<(i64, String)> = waiting
            .iter()
            .map(|w| (w.session, w.request.clone()))
            .collect();
        self.seen.retain(|key, _| current.contains(key));
        let mut due = Due::default();
        for w in waiting {
            let key = (w.session, w.request.clone());
            match self.seen.get_mut(&key) {
                None => {
                    self.seen.insert(
                        key,
                        Seen {
                            since: now,
                            escalated: false,
                        },
                    );
                    due.notify.push(w.clone());
                }
                Some(seen) => {
                    if !seen.escalated && now.saturating_sub(seen.since) >= ESCALATE_AFTER_MS {
                        seen.escalated = true;
                        due.escalate.push(w.clone());
                    }
                }
            }
        }
        due
    }
    /// The request was answered: forget it at once.
    pub fn answered(&mut self, session: i64, request: &str) {
        self.seen.remove(&(session, request.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{QuestionItem, QuestionOption};

    fn option(label: &str, description: &str) -> QuestionOption {
        QuestionOption {
            id: label.to_lowercase(),
            label: label.into(),
            description: description.into(),
        }
    }
    fn question(id: &str, multiple: bool, allow_custom: bool) -> Pending {
        Pending::Question(Question {
            id: id.into(),
            title: String::new(),
            auto_resolve_at: None,
            items: vec![QuestionItem {
                id: "q".into(),
                prompt: "How should the branch catch up?".into(),
                multiple,
                allow_custom,
                options: vec![
                    option("Merge main (Recommended)", "Keeps history"),
                    option("Rebase", ""),
                ],
            }],
        })
    }
    fn approval(can_allow_once: bool) -> Pending {
        Pending::Approval(Approval {
            id: "p1".into(),
            title: "Run git push?".into(),
            detail: "git push origin feat/x".into(),
            can_remember: true,
            can_allow_once,
        })
    }
    fn waiting(session: i64, request: &str) -> Waiting {
        Waiting {
            mono: "m".into(),
            session,
            request: request.into(),
        }
    }

    #[test]
    fn the_message_lists_the_question_options_and_free_text() {
        let text = message(7, "Fix CI", &question("a", false, true));
        assert!(text.starts_with("[Session needs input] Fix CI (7)\n"));
        assert!(text.contains("Question: How should the branch catch up?"));
        assert!(text.contains("  1. Merge main (Recommended) - Keeps history\n"));
        assert!(text.contains("  2. Rebase\n"));
        assert!(text.contains("free text allowed"));
        assert!(text.contains("sessions.answer {sessionId:7"));
        let closed = message(7, "Fix CI", &question("a", true, false));
        assert!(closed.contains("Several options may be chosen; free text not allowed"));
    }

    #[test]
    fn the_message_says_what_a_permission_prompt_asks() {
        let text = message(3, "Ship", &approval(true));
        assert!(text.starts_with("[Session needs input] Ship (3)"));
        assert!(text.contains("Asked: Run git push?"));
        assert!(text.contains("git push origin feat/x"));
        assert!(text.contains("approve:true"));
        assert_eq!(approval(true).summary(), "Run git push?");
        assert_eq!(
            question("a", false, true).api_value(),
            json!({"kind":"question","summary":"How should the branch catch up?"})
        );
    }

    #[test]
    fn answers_resolve_by_number_label_text_and_skip() {
        let q = question("a", false, true);
        let labels = |r: Resolved| match r {
            Resolved::Answers(Some(a)) => a,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            labels(resolve(&q, &json!({"choice":1})).unwrap()),
            vec![vec!["Merge main (Recommended)".to_string()]]
        );
        assert_eq!(
            labels(resolve(&q, &json!({"choice":"rebase"})).unwrap()),
            vec![vec!["Rebase".to_string()]]
        );
        assert_eq!(
            labels(resolve(&q, &json!({"text":"Squash it"})).unwrap()),
            vec![vec!["Squash it".to_string()]]
        );
        assert_eq!(
            resolve(&q, &json!({"skip":true})).unwrap(),
            Resolved::Answers(None)
        );
        let many = question("b", true, false);
        assert_eq!(
            labels(resolve(&many, &json!({"choice":[2,"Merge main (Recommended)"]})).unwrap()),
            vec![vec![
                "Rebase".to_string(),
                "Merge main (Recommended)".to_string()
            ]]
        );
    }

    #[test]
    fn answers_that_do_not_match_are_refused() {
        let q = question("a", false, false);
        assert!(resolve(&q, &json!({"choice":3})).is_err());
        assert!(resolve(&q, &json!({"choice":0})).is_err());
        assert!(resolve(&q, &json!({"choice":"Squash"})).is_err());
        assert!(resolve(&q, &json!({"choice":[1,2]})).is_err());
        assert!(resolve(&q, &json!({"text":"anything"})).is_err());
        assert!(resolve(&q, &json!({"approve":true})).is_err());
        assert!(resolve(&q, &json!({"answers":[{"choice":1},{"choice":1}]})).is_err());
        assert!(resolve(&q, &json!({})).is_err());
        assert!(resolve(&q, &json!({"skip":true,"choice":1})).is_err());
        assert!(resolve(&approval(true), &json!({"choice":1})).is_err());
    }

    #[test]
    fn a_permission_is_allowed_once_or_denied_never_widened() {
        assert_eq!(
            resolve(&approval(true), &json!({"approve":true})).unwrap(),
            Resolved::Approve(true)
        );
        assert_eq!(
            resolve(&approval(false), &json!({"approve":false})).unwrap(),
            Resolved::Approve(false)
        );
        assert!(resolve(&approval(false), &json!({"approve":true})).is_err());
    }

    #[test]
    fn each_request_notifies_once_and_a_new_one_again() {
        let mut tracker = Tracker::default();
        let first = tracker.observe(0, &[waiting(1, "a")]);
        assert_eq!(first.notify, vec![waiting(1, "a")]);
        assert!(tracker.observe(1_000, &[waiting(1, "a")]).notify.is_empty());
        // Answered: a later question in the same session notifies again.
        let next = tracker.observe(2_000, &[waiting(1, "b")]);
        assert_eq!(next.notify, vec![waiting(1, "b")]);
        tracker.answered(1, "b");
        assert_eq!(
            tracker.observe(3_000, &[waiting(1, "b")]).notify,
            vec![waiting(1, "b")]
        );
    }

    #[test]
    fn an_unanswered_request_escalates_once_after_the_wait() {
        let mut tracker = Tracker::default();
        tracker.observe(1_000, &[waiting(1, "a")]);
        assert!(tracker
            .observe(1_000 + ESCALATE_AFTER_MS - 1, &[waiting(1, "a")])
            .escalate
            .is_empty());
        let due = tracker.observe(1_000 + ESCALATE_AFTER_MS, &[waiting(1, "a")]);
        assert_eq!(due.escalate, vec![waiting(1, "a")]);
        assert!(tracker
            .observe(1_000 + 2 * ESCALATE_AFTER_MS, &[waiting(1, "a")])
            .escalate
            .is_empty());
        // Answered in time: nothing escalates.
        tracker.observe(0, &[waiting(2, "x")]);
        tracker.observe(10, &[]);
        assert!(tracker
            .observe(ESCALATE_AFTER_MS * 3, &[waiting(2, "x")])
            .escalate
            .is_empty());
    }

    #[test]
    fn validation_checks_the_shape() {
        assert!(validate_input(&json!({"choice":1})).is_ok());
        assert!(validate_input(&json!({"answers":[{"choice":"a","text":"b"}]})).is_ok());
        assert!(validate_input(&json!({"skip":"yes"})).is_err());
        assert!(validate_input(&json!({"choice":{"a":1}})).is_err());
        assert!(validate_input(&json!({"answers":[{"other":1}]})).is_err());
        assert!(validate_input(&json!({"approve":true,"text":"x"})).is_err());
    }
}
