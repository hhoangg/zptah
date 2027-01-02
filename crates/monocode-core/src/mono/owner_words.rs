//! What a person typed for the turn a conversation runs now. Some app actions are open only when
//! the owner asks for them in the chat: they read it here. Slack, habits, heartbeats, workflows,
//! other Monos, reports and the app's own messages leave no words, and a turn's words end with it.
use regex::Regex;
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex, OnceLock,
};

/// The message that runs now, or ran last, in a conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    /// Goes up by one with every message of the conversation, typed or not.
    pub number: u64,
    /// `None`: nobody typed it, or its run is over.
    pub text: Option<String>,
}

#[derive(Default)]
struct Entry {
    run: u64,
    said: Said,
}

static RUNS: AtomicU64 = AtomicU64::new(1);
static SAID: Mutex<Option<HashMap<i64, Entry>>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut HashMap<i64, Entry>) -> R) -> R {
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    f(said.get_or_insert_with(HashMap::new))
}

/// A run of `conversation`. Dropping it ends its words.
pub struct Run {
    conversation: i64,
    run: u64,
}

/// A run starts. `words`: what a person typed for it, `None` when nobody did.
pub fn begin(conversation: i64, words: Option<&str>) -> Run {
    let run = Run {
        conversation,
        run: RUNS.fetch_add(1, Ordering::Relaxed),
    };
    with(|all| all.entry(conversation).or_default().run = run.run);
    run.say(words);
    run
}

impl Run {
    /// A later message of the same run: it replaces what the earlier ones said.
    pub fn say(&self, words: Option<&str>) {
        with(|all| {
            if let Some(entry) = all
                .get_mut(&self.conversation)
                .filter(|e| e.run == self.run)
            {
                entry.said.number += 1;
                entry.said.text = words.filter(|w| !w.trim().is_empty()).map(str::to_owned);
            }
        })
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        with(|all| {
            if let Some(entry) = all
                .get_mut(&self.conversation)
                .filter(|e| e.run == self.run)
            {
                entry.said.text = None;
            }
        })
    }
}

pub fn said(conversation: i64) -> Said {
    with(|all| {
        all.get(&conversation)
            .map(|e| e.said.clone())
            .unwrap_or_default()
    })
}

/// The message without what it quotes: a diff comment carries a line of the code, and a pasted
/// block is not the user's request. `quoted` says what stands for a quote inside a line (`None`:
/// a comma).
pub fn unquoted(text: &str, quoted: impl Fn(&str) -> Option<String>) -> String {
    static CODE: OnceLock<Regex> = OnceLock::new();
    static QUOTE: OnceLock<Regex> = OnceLock::new();
    let mut fenced = false;
    let text = text
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            if line.starts_with("```") || line.starts_with("~~~") {
                fenced = !fenced;
                return false;
            }
            !fenced && !line.starts_with('>')
        })
        .collect::<Vec<_>>()
        .join("\n");
    let code = CODE.get_or_init(|| Regex::new(r"`[^`]*`?").expect("a valid pattern"));
    let text = code.replace_all(&text, " , ");
    // A quote that never ends takes the rest with it.
    let quote = QUOTE.get_or_init(|| {
        Regex::new(
            r#""([^"]*)("|$)|“([^”]*)(”|$)|«([^»]*)(»|$)|(?:^|\s)'([^']*)'(?:[\s.,!?;]|$)|‘([^’]*)(’|$)"#,
        )
        .expect("a valid pattern")
    });
    let text = quote.replace_all(&text, |found: &regex::Captures| {
        let inner = [1, 3, 5, 7, 8]
            .iter()
            .find_map(|i| found.get(*i))
            .map_or("", |m| m.as_str());
        quoted(inner).map_or_else(|| " , ".to_owned(), |text| format!(" {text} "))
    });
    text.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_of_a_turn_end_with_it_and_a_later_message_replaces_them() {
        let id = 9_100_001;
        assert_eq!(said(id), Said::default());
        let run = begin(id, Some("stop"));
        let first = said(id);
        assert_eq!(first.text.as_deref(), Some("stop"));
        run.say(Some("no, go on"));
        assert_eq!(said(id).text.as_deref(), Some("no, go on"));
        assert_eq!(said(id).number, first.number + 1);
        run.say(None);
        assert_eq!(said(id).text, None, "a message nobody typed");
        run.say(Some("again"));
        drop(run);
        assert_eq!(said(id).text, None, "the run is over");
        let late = begin(id, Some("old"));
        let now = begin(id, Some("new"));
        late.say(Some("late"));
        drop(late);
        assert_eq!(said(id).text.as_deref(), Some("new"), "another run has it");
        drop(now);
    }
}
