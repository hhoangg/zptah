use super::{Session, Store};
use serde_json::{json, Value};
use std::collections::HashMap;

/// When a session was last archived and unarchived, in Unix milliseconds. Kept
/// as a small setting per session, so a database written before it existed
/// simply has none: both fields default to unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ArchiveTimes {
    pub archived_at: Option<u64>,
    pub unarchived_at: Option<u64>,
}

impl ArchiveTimes {
    /// `archivedAt` of the app API: null unless archived. A session archived
    /// before times were recorded has none, so its last update stands in (the
    /// archive can only be later); null when even that is unknown.
    pub fn archived_at(&self, session: &Session) -> Option<u64> {
        session.archived.then(|| {
            self.archived_at
                .or_else(|| (session.updated_at > 0).then_some(session.updated_at))
        })?
    }
    /// `lastActivityAt` of the app API: the newest of the last message and the
    /// last unarchive; null when neither is known.
    pub fn last_activity_at(&self, session: &Session) -> Option<u64> {
        let at = session.updated_at.max(self.unarchived_at.unwrap_or(0));
        (at > 0).then_some(at)
    }
}

impl Store {
    fn archive_times_key(id: i64) -> String {
        format!("archive-times:{id}")
    }
    pub fn archive_times(&self, id: i64) -> ArchiveTimes {
        self.setting(&Self::archive_times_key(id))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }
    pub(super) fn record_archive_time(&self, id: i64, archived: bool) -> Result<(), String> {
        let mut times = self.archive_times(id);
        let now = crate::response::now_ms();
        if archived {
            times.archived_at = Some(now);
        } else {
            times.archived_at = None;
            times.unarchived_at = Some(now);
        }
        self.save_setting(
            &Self::archive_times_key(id),
            &serde_json::to_string(&times).map_err(|e| e.to_string())?,
        )
    }
    /// The fields `sessions.list` and `sessions.read` add per session. Git is
    /// only asked (`git`) for a single session, never for a whole list.
    pub fn app_session_facts(
        &self,
        sessions: &[&Session],
        git: bool,
    ) -> Result<HashMap<i64, Value>, String> {
        let dirs: HashMap<i64, String> = self.working_dirs()?.into_iter().collect();
        Ok(sessions
            .iter()
            .map(|session| {
                let times = self.archive_times(session.id);
                let path = dirs
                    .get(&session.id)
                    .and_then(|dir| crate::session_worktree::recorded_worktree(&session.cwd, dir));
                let (dirty, unpushed) = match (&path, git) {
                    (Some(path), true) => {
                        crate::session_worktree::inspect(std::path::Path::new(path))
                    }
                    _ => (None, None),
                };
                let mut facts = json!({
                    "archivedAt": times.archived_at(session),
                    "lastActivityAt": times.last_activity_at(session),
                    "worktreePath": path,
                    "worktreeDirty": dirty,
                    "worktreeUnpushed": unpushed,
                });
                // Only a session started with a goal has these, so a Mono can filter on them.
                if let Some(goal) = self
                    .agent_settings(session.id)
                    .ok()
                    .flatten()
                    .and_then(|settings| settings.goal)
                {
                    facts["goal"] = json!(goal.condition);
                    facts["goalStatus"] = json!(goal.status.id());
                    facts["goalReason"] = json!(goal.reason);
                    facts["goalTurns"] = json!(goal.turns);
                    facts["goalMaxTurns"] = json!(goal.max_turns);
                }
                (session.id, facts)
            })
            .collect())
    }

    /// A launch is recoverable as an unsent draft if the app exits before its
    /// provider accepts it. Queue delivery uses this same stable message ID.
    pub fn prepare_app_prompt(&self, id: i64, request: &str, prompt: &str) -> Result<(), String> {
        let mut state = self.follow_ups(id)?;
        let message_id = format!("app-prompt-{}", crate::mono::files::content_hash(request));
        if state.draft.is_none() && !state.messages.iter().any(|m| m.id == message_id) {
            state.revision += 1;
            state.draft = Some(crate::follow_up::Message {
                id: message_id,
                text: prompt.into(),
                ..Default::default()
            });
            self.save_follow_ups(id, &state)?;
        }
        Ok(())
    }
    /// Reserve a request's child durably before its UI/provider is installed.
    /// Shared stores use a deterministic desktop ID; legacy stores reserve their
    /// numeric ID and mapping in the same SQLite transaction.
    pub fn create_app_session(
        &self,
        caller: i64,
        request: &str,
        fingerprint: &str,
        provider: &str,
        project: &str,
    ) -> Result<(Session, bool), String> {
        let key = format!(
            "operator-app-launch:{caller}:{}",
            crate::mono::files::content_hash(request)
        );
        let previous = self
            .setting(&key)?
            .map(|raw| serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string()))
            .transpose()?;
        if previous
            .as_ref()
            .is_some_and(|v| v["fingerprint"] != fingerprint)
        {
            return Err("Request ID was already used with different input".into());
        }
        if let Some(id) = previous.as_ref().and_then(|v| v["sessionId"].as_i64()) {
            return self
                .sessions()?
                .into_iter()
                .find(|s| s.id == id)
                .map(|s| (s, false))
                .ok_or("The session created by this request was removed".into());
        }
        if self.shared.is_some() {
            self.save_setting(&key, &json!({"fingerprint":fingerprint}).to_string())?;
            let original = format!(
                "operator-{}",
                crate::mono::files::content_hash(&format!("{caller}:{request}"))
            );
            let result = self.shared_create_named(provider, project, &original)?;
            self.save_setting(
                &key,
                &json!({"fingerprint":fingerprint,"sessionId":result.0.id}).to_string(),
            )?;
            return Ok(result);
        }
        let transaction = self
            .conn
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        let session = self.create(provider, project)?;
        self.save_setting(
            &key,
            &json!({"fingerprint":fingerprint,"sessionId":session.id}).to_string(),
        )?;
        transaction.commit().map_err(|e| e.to_string())?;
        Ok((session, true))
    }

    pub fn app_conversation(
        &self,
        id: i64,
        input: &Value,
        busy: bool,
        has_draft: bool,
    ) -> Result<Value, String> {
        // A remote (cloud) session has no row in the local or shared session table: its
        // transcript lives on its host and `load` reads it from there.
        let remote = self.remote_session(id)?.is_some();
        let blocks = if self.shared.is_some() && !remote {
            self.shared_blocks(id)?
        } else {
            let mut blocks: Vec<Value> = Vec::new();
            for (i, row) in self.load(id)?.rows.into_iter().enumerate() {
                if !row.first && !blocks.is_empty() {
                    let block = blocks.last_mut().unwrap();
                    let text = block["text"].as_str().unwrap_or("").to_owned() + &row.text;
                    block["text"] = json!(text);
                } else {
                    blocks.push(json!({"id":format!("row-{i}"),"role":row.role,"text":row.text}));
                }
            }
            blocks
        };
        let mut page = crate::app_access::conversation_page(&blocks, input)?;
        page["sessionId"] = json!(id);
        page["busy"] = json!(busy);
        page["hasDraft"] = json!(has_draft || blocks.iter().any(|b| b["draft"] == true));
        if let Some(session) = self.sessions()?.into_iter().find(|s| s.id == id) {
            page["title"] = json!(session.title);
            if let Some(Value::Object(facts)) =
                self.app_session_facts(&[&session], true)?.remove(&id)
            {
                for (key, value) in facts {
                    page[key] = value;
                }
            }
        }
        Ok(page)
    }
}

#[cfg(test)]
mod goal_tests {
    use super::*;
    use crate::goal::{Goal, Outcome};

    #[test]
    fn sessions_list_and_read_report_the_goal_and_its_status_from_storage() {
        let store = Store::open_monocode(std::path::Path::new(":memory:")).unwrap();
        let plain = store.create("claude", "/project").unwrap();
        let goaled = store.create("claude", "/project").unwrap();
        let mut settings = crate::agent::Settings {
            goal: Some(Goal {
                condition: "PR opened, CI green".into(),
                max_turns: 30,
                ..Goal::default()
            }),
            ..Default::default()
        };
        store
            .configure_agent(goaled.id, "claude", &settings)
            .unwrap();
        let sessions = store.sessions().unwrap();
        let refs: Vec<_> = sessions.iter().collect();
        let facts = store.app_session_facts(&refs, false).unwrap();
        assert_eq!(facts[&goaled.id]["goal"], "PR opened, CI green");
        assert_eq!(facts[&goaled.id]["goalStatus"], "running");
        assert!(facts[&goaled.id]["goalReason"].is_null());
        assert_eq!(facts[&goaled.id]["goalMaxTurns"], 30);
        // A session without a goal has none of the fields, so a Mono can filter on them.
        assert!(facts[&plain.id].get("goal").is_none());
        assert!(facts[&plain.id].get("goalStatus").is_none());

        // The run ends at the turn limit: the status is saved and read back after a reload.
        settings
            .goal
            .as_mut()
            .unwrap()
            .apply(Outcome::not_met("turn limit (30 turns)", 30));
        settings.revision = 1;
        store
            .configure_agent(goaled.id, "claude", &settings)
            .unwrap();
        let facts = store.app_session_facts(&refs, false).unwrap();
        assert_eq!(facts[&goaled.id]["goalStatus"], "notMet");
        assert_eq!(facts[&goaled.id]["goalReason"], "turn limit (30 turns)");
        assert_eq!(facts[&goaled.id]["goalTurns"], 30);
        let page = store
            .app_conversation(goaled.id, &json!({}), false, false)
            .unwrap();
        assert_eq!(page["goalStatus"], "notMet");
        assert_eq!(page["goal"], "PR opened, CI green");
    }
}
