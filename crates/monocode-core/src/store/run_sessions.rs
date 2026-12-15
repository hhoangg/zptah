//! Finds the side sessions a Mono's run left behind, by their title and the start of their first
//! message. Bounded: only sessions whose title matches are looked into, and only the head of
//! their history is read.
use super::Store;
use rusqlite::params;

/// How much of a history the shared schema's `blocks_json` is read for: enough for the first
/// block of a run, whose prompt starts it.
const HEAD_CHARS: usize = 1024;

impl Store {
    /// The sessions titled `<anything> · <run_name>` (what a Mono's run is called) whose first
    /// message starts with `prompt_prefix`. Never reads a whole transcript.
    pub fn run_sessions(&self, run_name: &str, prompt_prefix: &str) -> Result<Vec<i64>, String> {
        let title = format!(
            "%\u{b7} {}",
            run_name
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let mut found = Vec::new();
        if self.shared.is_some() {
            // The first block is `{"id":..,"role":"user",..,"text":"<prompt>"..}`: the prompt
            // is read back as the JSON string it was saved as.
            let quoted = serde_json::to_string(prompt_prefix).map_err(|e| e.to_string())?;
            let needle = format!("\"text\":{}", quoted.trim_end_matches('"'));
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, substr(blocks_json,1,?2) FROM sessions WHERE title LIKE ?1 ESCAPE '\\'",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![title, HEAD_CHARS as i64], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(|e| e.to_string())?;
            for row in rows {
                let (id, head) = row.map_err(|e| e.to_string())?;
                if head.contains(&needle) {
                    found.push(self.shared_register(&id)?);
                }
            }
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT s.id, (SELECT substr(body,1,?2) FROM native_rows r
                       WHERE r.session_id=s.id ORDER BY r.row_ix LIMIT 1)
                     FROM native_sessions s WHERE s.title LIKE ?1 ESCAPE '\\'",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![title, prompt_prefix.chars().count() as i64], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
                })
                .map_err(|e| e.to_string())?;
            for row in rows {
                let (id, head) = row.map_err(|e| e.to_string())?;
                if head.is_some_and(|head| head == prompt_prefix) {
                    found.push(id);
                }
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const PROMPT: &str = "[Heartbeat] An inactivity wake-up";

    #[test]
    fn native_runs_match_on_title_and_first_message_only() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let run = store.create("codex", "/home").unwrap();
        store.title(run.id, "Cat \u{b7} Heartbeat").unwrap();
        let other_title = store.create("codex", "/home").unwrap();
        store.title(other_title.id, "Cat chat").unwrap();
        let typed = store.create("codex", "/home").unwrap();
        store.title(typed.id, "Cat \u{b7} Heartbeat").unwrap();
        for (id, text) in [
            (run.id, format!("{PROMPT} from zptah, more")),
            (other_title.id, format!("{PROMPT} from zptah")),
            (typed.id, "I typed this title myself".to_owned()),
        ] {
            store
                .conn
                .execute(
                    "INSERT INTO native_rows(session_id,row_ix,role,body,first) VALUES(?1,0,'user',?2,1)",
                    params![id, text],
                )
                .unwrap();
        }
        assert_eq!(
            store.run_sessions("Heartbeat", PROMPT).unwrap(),
            vec![run.id]
        );
    }

    #[test]
    fn shared_runs_read_only_the_head_of_the_blocks() {
        let store = Store::open_monocode(Path::new(":memory:")).unwrap();
        let run = store.create("codex", "/home").unwrap();
        let typed = store.create("codex", "/home").unwrap();
        for (session, text) in [(run.id, PROMPT), (typed.id, "typed by hand")] {
            let id = store.persisted_session_id(session).unwrap();
            let blocks = format!(
                r#"[{{"id":"b","role":"user","internal":true,"text":"{text} from zptah"}}]"#
            );
            store
                .conn
                .execute(
                    "UPDATE sessions SET title='Cat \u{b7} Heartbeat', blocks_json=?2 WHERE id=?1",
                    params![id, blocks],
                )
                .unwrap();
        }
        assert_eq!(
            store.run_sessions("Heartbeat", PROMPT).unwrap(),
            vec![run.id]
        );
    }
}
