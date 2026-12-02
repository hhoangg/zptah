//! A Claude session's goal (`/goal <condition>`): what is sent to the CLI before the prompt, the
//! turn limit zptah enforces itself, and how the run's outcome is read from the stream.
//!
//! Claude Code's `/goal` installs a session Stop hook that keeps the session working until the
//! condition holds, and `--max-turns` applies per prompt and ends the run with an error, so the
//! limit that bounds the whole goal is counted here: every assistant message of the main thread
//! is one turn, and the run is stopped cleanly when it would start one more than the limit.
use super::*;
use crate::goal::{Outcome, Status};

/// The `/goal` command and the prompt, in the order they are written to the CLI.
pub(super) struct Start {
    /// Message ID of the prompt, so its replay can be told from the goal's own turn.
    pub prompt_id: String,
    pub goal: String,
}

/// Whether a run sets its session's goal: only the first run of a Claude session while the goal
/// is still running. A later run resumes the session, which keeps the goal Claude Code holds.
pub fn runs_goal(kind: Kind, provider_id: Option<&str>, settings: &crate::agent::Settings) -> bool {
    kind == Kind::Claude
        && provider_id.is_none()
        && settings
            .goal
            .as_ref()
            .is_some_and(crate::goal::Goal::active)
}

impl Protocol {
    /// The goal command to write before the prompt, when this run sets one. The prompt is then
    /// queued behind the goal's own acknowledging turn, so that turn's result must not end the
    /// run: the prompt is tracked like a steer until the CLI replays it.
    pub(super) fn goal_start(&mut self) -> Option<Start> {
        if !self.goal_set_pending {
            return None;
        }
        self.goal_set_pending = false;
        let goal = self.request.settings.goal.as_ref()?;
        Some(Start {
            prompt_id: uuid::Uuid::new_v4().to_string(),
            goal: goal.command(),
        })
    }

    /// Reads the goal's part of one frame. Returns true when the turn limit ended the run: the
    /// frame is then fully handled and `events` end with `Done`.
    pub(super) fn goal_observe(
        &mut self,
        v: &Value,
        events: &mut Vec<Event>,
        stdin: &mut impl Write,
    ) -> bool {
        if !self.goal_active || self.request.kind != Kind::Claude {
            return false;
        }
        match v["type"].as_str() {
            Some("active_goal") => {
                // Claude Code reports the goal after each check: a value while it is unmet (with
                // the checker's last reason) and null once it is met or cleared.
                if v["value"].is_null() {
                    self.goal_cleared = true;
                } else {
                    self.goal_seen = true;
                    self.goal_last_reason = v["value"]["last_reason"]
                        .as_str()
                        .filter(|r| !r.trim().is_empty())
                        .map(str::to_owned);
                }
            }
            Some("system") if v["subtype"] == "informational" => {
                if let Some(note) = v["content"].as_str() {
                    // "Goal cleared after an unrecoverable error (...)" and "Goal paused ...".
                    if note.starts_with("Goal cleared after") || note.starts_with("Goal paused") {
                        self.goal_note = Some(crate::response::limit(note, 300));
                    }
                }
            }
            Some("assistant")
                if v["parent_tool_use_id"].is_null()
                    && v["message"]["model"] != "<synthetic>"
                    && !v["message"]["content"]
                        .as_array()
                        .is_some_and(|content| content.is_empty()) =>
            {
                // One API message is streamed as several frames that share its ID.
                let id = v["message"]["id"].as_str();
                if id.is_none() || id != self.goal_last_message.as_deref() {
                    self.goal_last_message = id.map(str::to_owned);
                    self.goal_turns += 1;
                }
                let limit = self
                    .request
                    .settings
                    .goal
                    .as_ref()
                    .map_or(crate::goal::DEFAULT_MAX_TURNS, |g| g.max_turns);
                if self.goal_turns > limit {
                    self.goal_limit(limit, events, stdin);
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    /// Ends the run at the turn limit: the outcome, a line in the transcript (it is what the
    /// completion report quotes), a best-effort interrupt of the CLI, and no reuse of the process.
    fn goal_limit(&mut self, limit: u32, events: &mut Vec<Event>, stdin: &mut impl Write) {
        self.goal_active = false;
        self.goal_stopped = true;
        let condition = self
            .request
            .settings
            .goal
            .as_ref()
            .map(|g| g.condition.clone())
            .unwrap_or_default();
        events.push(Event::Goal(Outcome::not_met(
            format!("turn limit ({limit} turns)"),
            limit,
        )));
        self.text(
            "goal-limit",
            &format!(
                "Goal not reached: turn limit ({limit} turns). The session was stopped before it confirmed: {condition}"
            ),
            false,
            events,
        );
        let _ = self.interrupt(stdin);
        events.push(Event::Done);
        self.done = true;
    }

    /// The outcome of a run that ended on its own, once. `None` when no goal was running.
    pub(super) fn goal_finish(&mut self) -> Option<Event> {
        if !self.goal_active {
            return None;
        }
        self.goal_active = false;
        let turns = self.goal_turns;
        let outcome = if let Some(note) = self.goal_note.take() {
            Outcome::not_met(note, turns)
        } else if self.goal_cleared {
            Outcome {
                status: Status::Met,
                reason: None,
                turns,
            }
        } else if self.goal_seen {
            // Still active when the run ended: the checker's last words say what was missing.
            let reason = self
                .goal_last_reason
                .take()
                .map(|r| format!("the session ended while the goal was still unmet: {r}"))
                .unwrap_or_else(|| "the session ended while the goal was still unmet".into());
            Outcome::not_met(reason, turns)
        } else {
            Outcome {
                status: Status::Unconfirmed,
                reason: Some("Claude did not report whether the goal was met".into()),
                turns,
            }
        };
        Some(Event::Goal(outcome))
    }
}
