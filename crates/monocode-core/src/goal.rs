//! A completion condition for a Claude session, the way Claude Code's `/goal <condition>` takes
//! one: while the goal is active a Stop hook keeps the session working until the condition holds.
//!
//! The condition, its turn limit and how the last run ended live in [`Goal`], which a session's
//! saved settings carry, so the status survives a restart and `sessions.list` / `sessions.read`
//! can report it. Only the Claude harness has `/goal`.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The longest condition, in characters (after whitespace is collapsed).
pub const MAX_CHARS: usize = 500;
/// Assistant turns one run may use while the goal is active when the caller names no limit.
///
/// Chosen from the turn counts of real local Claude sessions: the median session used about 55
/// turns, 75% under about 100 and 90% under about 170; sessions that opened a pull request had a
/// median of about 65 and a 75th percentile of about 110. 200 covers an implement, test, push,
/// PR and CI session with room to spare while stopping a runaway loop within a few dollars.
pub const DEFAULT_MAX_TURNS: u32 = 200;
/// The largest `goalMaxTurns` a caller may ask for.
pub const MAX_TURNS: u32 = 500;
/// Refusal for a goal on any other harness.
pub const CLAUDE_ONLY: &str = "goal is only supported for Claude sessions";
/// Refusal for a goal on a cloud session, whose Claude runs through another driver.
pub const NOT_CLOUD: &str = "goal is not supported for cloud sessions yet";
/// Words `/goal` itself reads as "clear the goal", so they are never a condition.
const RESERVED: [&str; 6] = ["clear", "stop", "off", "reset", "none", "cancel"];

/// How a goal stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Set, and the session has not ended since.
    #[default]
    Running,
    /// Claude reported the condition met.
    Met,
    /// The run ended without the condition met: turn limit, stopped by the user or failed.
    NotMet,
    /// The run ended cleanly but Claude did not say whether the condition held.
    Unconfirmed,
}

impl Status {
    /// The value `sessions.list` and `sessions.read` report.
    pub fn id(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Met => "met",
            Self::NotMet => "notMet",
            Self::Unconfirmed => "unconfirmed",
        }
    }
    /// The words a badge or a report shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Goal running",
            Self::Met => "Goal met",
            Self::NotMet => "Goal not met",
            Self::Unconfirmed => "Goal unconfirmed",
        }
    }
}

/// A session's goal and the state of its last run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Goal {
    pub condition: String,
    /// The most assistant turns a run may use while the goal is active.
    pub max_turns: u32,
    pub status: Status,
    /// Why the goal is not met or unconfirmed (for example "turn limit (200 turns)").
    pub reason: Option<String>,
    /// Assistant turns the last run used.
    pub turns: u32,
}

/// What a run learned about its goal when it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub status: Status,
    pub reason: Option<String>,
    pub turns: u32,
}

impl Outcome {
    pub fn not_met(reason: impl Into<String>, turns: u32) -> Self {
        Self {
            status: Status::NotMet,
            reason: Some(reason.into()),
            turns,
        }
    }
}

/// How a run that set (or kept running) a goal ended: Claude's own word when the run reported
/// one, else the user's stop or the failure that ended it. `None` for a run with no goal, or a
/// clean end that never reached the goal's check (nothing to record).
pub fn settle(
    reported: Option<Outcome>,
    goal_run: bool,
    stopped: bool,
    error: Option<&str>,
) -> Option<Outcome> {
    reported.or_else(|| {
        if !goal_run {
            None
        } else if stopped {
            Some(Outcome::not_met("stopped by the user", 0))
        } else {
            error.map(|error| {
                Outcome::not_met(format!("failed: {}", crate::response::limit(error, 200)), 0)
            })
        }
    })
}

impl Goal {
    /// A goal is only enforced (turn limit, outcome) while it is running.
    pub fn active(&self) -> bool {
        self.status == Status::Running
    }
    /// The message that sets this goal in Claude Code.
    pub fn command(&self) -> String {
        format!("/goal {}", self.condition)
    }
    /// Records how a run ended. A goal that is already settled keeps its first answer.
    pub fn apply(&mut self, outcome: Outcome) {
        if !self.active() {
            return;
        }
        self.status = outcome.status;
        self.reason = outcome.reason;
        self.turns = outcome.turns;
    }
    /// The line a completion report leads with.
    pub fn report_line(&self) -> String {
        let reason = self
            .reason
            .as_deref()
            .map(|r| format!(" ({r})"))
            .unwrap_or_default();
        format!(
            "[{}{reason}: {}]",
            self.status.label(),
            crate::response::limit(&self.condition, 200)
        )
    }
}

/// The condition with its whitespace collapsed, or why it is refused. A condition is one line of
/// visible text of at most [`MAX_CHARS`] characters and never a word `/goal` reads as a command.
pub fn condition(raw: &str) -> Result<String, String> {
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err("goal must not be empty".into());
    }
    if text.chars().count() > MAX_CHARS {
        return Err(format!("goal is at most {MAX_CHARS} characters"));
    }
    if text.chars().any(crate::mono::api::is_format_char) {
        return Err("goal must be plain visible text".into());
    }
    if RESERVED.contains(&text.to_lowercase().as_str()) {
        return Err(format!(
            "goal cannot be the single word \"{text}\"; describe what must be true"
        ));
    }
    Ok(text)
}

/// The turn limit of a start: the given one, or the default.
pub fn max_turns(input: &Value) -> Result<u32, String> {
    match input.get("goalMaxTurns") {
        None => Ok(DEFAULT_MAX_TURNS),
        Some(value) => value
            .as_u64()
            .filter(|n| (1..=u64::from(MAX_TURNS)).contains(n))
            .map(|n| n as u32)
            .ok_or_else(|| format!("goalMaxTurns must be a whole number from 1 to {MAX_TURNS}")),
    }
}

/// The shape checks of `sessions.start`, before the harness is known: the text, the limit, and
/// an explicit harness or a cloud target that cannot take a goal.
pub fn validate_input(input: &Value) -> Result<(), String> {
    let Some(goal) = input.get("goal") else {
        if input.get("goalMaxTurns").is_some() {
            return Err("goalMaxTurns requires goal".into());
        }
        return Ok(());
    };
    condition(goal.as_str().ok_or("goal must be text")?)?;
    max_turns(input)?;
    let named_other = input
        .get("harness")
        .and_then(Value::as_str)
        .is_some_and(|harness| {
            crate::provider::Kind::parse(harness) != Some(crate::provider::Kind::Claude)
        });
    if named_other {
        return Err(CLAUDE_ONLY.into());
    }
    if input.get("target").is_some() {
        return Err(NOT_CLOUD.into());
    }
    Ok(())
}

/// The goal a `sessions.start` sets on a session whose harness is `kind`, if it names one.
pub fn from_input(input: &Value, kind: crate::provider::Kind) -> Result<Option<Goal>, String> {
    validate_input(input)?;
    let Some(goal) = input.get("goal").and_then(Value::as_str) else {
        return Ok(None);
    };
    if kind != crate::provider::Kind::Claude {
        return Err(CLAUDE_ONLY.into());
    }
    Ok(Some(Goal {
        condition: condition(goal)?,
        max_turns: max_turns(input)?,
        ..Goal::default()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::Kind;
    use serde_json::json;

    #[test]
    fn a_goal_for_claude_is_accepted_with_the_default_limit() {
        let goal = from_input(
            &json!({"prompt":"x","harness":"claude","goal":"  PR opened,\n CI green  "}),
            Kind::Claude,
        )
        .unwrap()
        .unwrap();
        assert_eq!(goal.condition, "PR opened, CI green");
        assert_eq!(goal.max_turns, DEFAULT_MAX_TURNS);
        assert_eq!(goal.status, Status::Running);
        assert_eq!(goal.command(), "/goal PR opened, CI green");
    }

    #[test]
    fn no_goal_is_none_and_a_limit_alone_is_refused() {
        assert_eq!(from_input(&json!({"prompt":"x"}), Kind::Codex), Ok(None));
        assert_eq!(
            validate_input(&json!({"goalMaxTurns": 5})),
            Err("goalMaxTurns requires goal".into())
        );
    }

    #[test]
    fn another_harness_is_refused_by_name_or_by_the_effective_one() {
        assert_eq!(
            validate_input(&json!({"goal":"done","harness":"codex"})),
            Err(CLAUDE_ONLY.into())
        );
        // No harness named: the one the session ends up with decides.
        assert_eq!(
            from_input(&json!({"goal":"done"}), Kind::Codex),
            Err(CLAUDE_ONLY.into())
        );
        assert!(from_input(&json!({"goal":"done"}), Kind::Claude).is_ok());
    }

    #[test]
    fn empty_long_and_command_words_are_refused() {
        for goal in ["", "   \n\t ", "clear", "Stop", "OFF"] {
            assert!(condition(goal).is_err(), "{goal:?}");
        }
        assert!(condition(&"x".repeat(MAX_CHARS)).is_ok());
        assert!(condition(&"x".repeat(MAX_CHARS + 1)).is_err());
        assert!(condition("done\u{202e}").is_err());
        assert!(validate_input(&json!({"goal": 5})).is_err());
    }

    #[test]
    fn the_turn_limit_has_a_hard_upper_bound() {
        assert_eq!(max_turns(&json!({"goalMaxTurns": 1})), Ok(1));
        assert_eq!(
            max_turns(&json!({"goalMaxTurns": MAX_TURNS})),
            Ok(MAX_TURNS)
        );
        for bad in [
            json!(0),
            json!(MAX_TURNS + 1),
            json!("10"),
            json!(-1),
            json!(1.5),
        ] {
            assert!(max_turns(&json!({"goalMaxTurns": bad})).is_err());
        }
    }

    #[test]
    fn a_cloud_target_is_refused() {
        assert_eq!(
            validate_input(&json!({"goal":"done","target":{"kind":"codespace"}})),
            Err(NOT_CLOUD.into())
        );
    }

    #[test]
    fn status_moves_from_running_once_and_keeps_its_first_answer() {
        let mut goal = Goal {
            condition: "done".into(),
            max_turns: 10,
            ..Goal::default()
        };
        assert!(goal.active());
        goal.apply(Outcome::not_met("turn limit (10 turns)", 10));
        assert_eq!(goal.status, Status::NotMet);
        assert_eq!(goal.reason.as_deref(), Some("turn limit (10 turns)"));
        assert_eq!(goal.turns, 10);
        // A later run cannot turn a settled goal into another answer.
        goal.apply(Outcome {
            status: Status::Met,
            reason: None,
            turns: 3,
        });
        assert_eq!(goal.status, Status::NotMet);
        assert_eq!(
            goal.report_line(),
            "[Goal not met (turn limit (10 turns)): done]"
        );
        assert_eq!(Status::NotMet.id(), "notMet");
    }

    #[test]
    fn a_run_that_ended_without_claudes_word_is_stopped_or_failed() {
        let met = Outcome {
            status: Status::Met,
            reason: None,
            turns: 3,
        };
        // Claude's own word wins, even when the run is then torn down.
        assert_eq!(settle(Some(met.clone()), true, true, Some("x")), Some(met));
        assert_eq!(
            settle(None, true, true, None).unwrap().reason.as_deref(),
            Some("stopped by the user")
        );
        let failed = settle(None, true, false, Some("Provider exited")).unwrap();
        assert_eq!(failed.status, Status::NotMet);
        assert_eq!(failed.reason.as_deref(), Some("failed: Provider exited"));
        // A run with no goal, or one that ended cleanly without a word, records nothing.
        assert_eq!(settle(None, false, true, Some("x")), None);
        assert_eq!(settle(None, true, false, None), None);
    }

    #[test]
    fn a_goal_survives_the_settings_round_trip() {
        let goal = Goal {
            condition: "done".into(),
            max_turns: 7,
            status: Status::Met,
            reason: None,
            turns: 4,
        };
        let back: Goal = serde_json::from_str(&serde_json::to_string(&goal).unwrap()).unwrap();
        assert_eq!(back, goal);
        // A saved row without the goal fields still loads.
        assert_eq!(
            serde_json::from_str::<Goal>("{}").unwrap().status,
            Status::Running
        );
    }
}
