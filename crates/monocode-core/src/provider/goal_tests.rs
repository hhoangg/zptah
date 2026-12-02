//! A Claude session's goal: the command sequence, the turn limit and the outcome.
use super::*;
use crate::goal::{Goal, Outcome, Status};

fn goal_protocol(max_turns: u32, provider_id: Option<&str>) -> Protocol {
    let settings = crate::agent::Settings {
        goal: Some(Goal {
            condition: "PR opened, CI green".into(),
            max_turns,
            ..Goal::default()
        }),
        ..Default::default()
    };
    Protocol::new(Request {
        kind: Kind::Claude,
        binary: "unused".into(),
        cwd: "/tmp".into(),
        prompt: "Implement it".into(),
        provider_id: provider_id.map(str::to_owned),
        model: None,
        settings,
    })
}

fn written(out: &[u8]) -> Vec<Value> {
    out.split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect()
}

fn assistant(id: &str) -> Value {
    json!({"type":"assistant","message":{"id":id,"model":"claude-x","content":[{"type":"text","text":"working"}]}})
}

fn goal_event(events: &[Event]) -> Option<&Outcome> {
    events.iter().find_map(|event| match event {
        Event::Goal(outcome) => Some(outcome),
        _ => None,
    })
}

#[test]
fn the_goal_command_is_written_before_the_prompt() {
    let mut claude = goal_protocol(50, None);
    let mut out = Vec::new();
    claude.claude_prompt(&mut out).unwrap();
    let frames = written(&out);
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0]["message"]["content"], "/goal PR opened, CI green");
    assert_eq!(frames[1]["message"]["content"], "Implement it");
    // The prompt waits behind the goal's own turn, tracked like a steer.
    let id = frames[1]["uuid"].as_str().unwrap();
    assert!(claude.claude_unstarted_steers.contains(id));
    // Sent once.
    claude.claude_prompt(&mut out).unwrap();
    assert_eq!(written(&out).len(), 2);
}

#[test]
fn no_goal_command_without_a_running_goal_or_on_a_resumed_session() {
    let mut resumed = goal_protocol(50, Some("session-1"));
    let mut out = Vec::new();
    resumed.claude_prompt(&mut out).unwrap();
    assert_eq!(written(&out).len(), 1);
    assert!(resumed.claude_unstarted_steers.is_empty());

    let mut settled = goal_protocol(50, None);
    settled.request.settings.goal.as_mut().unwrap().status = Status::Met;
    settled.goal_set_pending = false;
    let mut out = Vec::new();
    settled.claude_prompt(&mut out).unwrap();
    assert_eq!(written(&out).len(), 1);

    let mut plain = protocol_without_goal();
    let mut out = Vec::new();
    plain.claude_prompt(&mut out).unwrap();
    let frames = written(&out);
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0]["message"]["content"], "Implement it");
}

fn protocol_without_goal() -> Protocol {
    Protocol::new(Request {
        kind: Kind::Claude,
        binary: "unused".into(),
        cwd: "/tmp".into(),
        prompt: "Implement it".into(),
        provider_id: None,
        model: None,
        settings: Default::default(),
    })
}

#[test]
fn only_claude_runs_a_goal() {
    let settings = goal_protocol(5, None).request.settings;
    assert!(runs_goal(Kind::Claude, None, &settings));
    assert!(!runs_goal(Kind::Codex, None, &settings));
    assert!(!runs_goal(Kind::Claude, Some("resumed"), &settings));
}

#[test]
fn the_goals_own_turn_does_not_end_the_run() {
    let mut claude = goal_protocol(50, None);
    let mut out = Vec::new();
    claude.claude_prompt(&mut out).unwrap();
    let prompt_id = written(&out)[1]["uuid"].as_str().unwrap().to_owned();
    // The acknowledging turn of /goal ends with a result while the prompt still waits.
    let events = claude
        .frame(
            json!({"type":"result","num_turns":1,"result":"Goal set"}),
            &mut Vec::new(),
        )
        .unwrap();
    assert!(!events.contains(&Event::Done));
    assert!(!claude.done);
    // The CLI picks the prompt up, works, and the real result ends the run.
    claude
        .frame(
            json!({"type":"user","isReplay":true,"uuid":prompt_id,"message":{"content":"Implement it"}}),
            &mut Vec::new(),
        )
        .unwrap();
    claude.frame(assistant("m1"), &mut Vec::new()).unwrap();
    let events = claude
        .frame(
            json!({"type":"result","num_turns":3,"result":"Done"}),
            &mut Vec::new(),
        )
        .unwrap();
    assert!(events.contains(&Event::Done));
}

#[test]
fn a_met_goal_reports_met_and_an_unmet_one_says_why() {
    let mut met = goal_protocol(50, None);
    met.frame(
        json!({"type":"active_goal","value":{"condition":"c","iterations":1,"set_at":1,"tokens_at_start":0,"last_reason":"CI still running"}}),
        &mut Vec::new(),
    )
    .unwrap();
    met.frame(json!({"type":"active_goal","value":null}), &mut Vec::new())
        .unwrap();
    let events = met
        .frame(
            json!({"type":"result","num_turns":4,"result":"Done"}),
            &mut Vec::new(),
        )
        .unwrap();
    assert_eq!(goal_event(&events).unwrap().status, Status::Met);
    assert_eq!(events.last(), Some(&Event::Done));

    let mut unmet = goal_protocol(50, None);
    unmet
        .frame(
            json!({"type":"active_goal","value":{"condition":"c","iterations":1,"set_at":1,"tokens_at_start":0,"last_reason":"CI still running"}}),
            &mut Vec::new(),
        )
        .unwrap();
    let events = unmet
        .frame(json!({"type":"result","result":"Stopped"}), &mut Vec::new())
        .unwrap();
    let outcome = goal_event(&events).unwrap();
    assert_eq!(outcome.status, Status::NotMet);
    assert!(outcome
        .reason
        .as_deref()
        .unwrap()
        .contains("CI still running"));

    let mut cleared = goal_protocol(50, None);
    cleared
        .frame(
            json!({"type":"system","subtype":"informational","content":"Goal cleared after an unrecoverable error (authentication failed): \"c\". Run /goal again to continue."}),
            &mut Vec::new(),
        )
        .unwrap();
    cleared
        .frame(json!({"type":"active_goal","value":null}), &mut Vec::new())
        .unwrap();
    let events = cleared
        .frame(json!({"type":"result","result":"x"}), &mut Vec::new())
        .unwrap();
    let outcome = goal_event(&events).unwrap();
    assert_eq!(outcome.status, Status::NotMet);
    assert!(outcome
        .reason
        .as_deref()
        .unwrap()
        .contains("unrecoverable error"));

    // Claude said nothing about the goal: the run is not called met.
    let mut silent = goal_protocol(50, None);
    let events = silent
        .frame(json!({"type":"result","result":"Done"}), &mut Vec::new())
        .unwrap();
    assert_eq!(goal_event(&events).unwrap().status, Status::Unconfirmed);
}

#[test]
fn the_run_stops_cleanly_at_the_turn_limit() {
    let mut claude = goal_protocol(2, None);
    let mut out = Vec::new();
    // One message streamed as several frames is one turn; sub-agents and synthetic notices
    // are not turns of the session.
    for frame in [
        assistant("m1"),
        assistant("m1"),
        json!({"type":"assistant","parent_tool_use_id":"sub","message":{"id":"s1","model":"claude-x","content":[{"type":"text","text":"x"}]}}),
        json!({"type":"assistant","message":{"id":"syn","model":"<synthetic>","content":[{"type":"text","text":"Goal set: c"}]}}),
        assistant("m2"),
    ] {
        let events = claude.frame(frame, &mut out).unwrap();
        assert!(!events.contains(&Event::Done), "{events:?}");
    }
    assert_eq!(claude.goal_turns, 2);
    let events = claude.frame(assistant("m3"), &mut out).unwrap();
    assert_eq!(events.last(), Some(&Event::Done));
    assert!(claude.done && claude.goal_stopped);
    let outcome = goal_event(&events).unwrap();
    assert_eq!(outcome.status, Status::NotMet);
    assert_eq!(outcome.reason.as_deref(), Some("turn limit (2 turns)"));
    let said = events
        .iter()
        .filter_map(|e| match e {
            Event::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert!(
        said.contains("Goal not reached: turn limit (2 turns)"),
        "{said}"
    );
    // The CLI is asked to stop, and the outcome is only reported once.
    assert!(written(&out)
        .iter()
        .any(|f| f["request"]["subtype"] == "interrupt"));
    assert!(claude.goal_finish().is_none());
}

#[test]
fn a_settled_goal_has_no_turn_limit() {
    let mut claude = goal_protocol(1, Some("resumed"));
    claude.request.settings.goal.as_mut().unwrap().status = Status::NotMet;
    for id in ["a", "b", "c"] {
        let events = claude.frame(assistant(id), &mut Vec::new()).unwrap();
        assert!(!events.contains(&Event::Done));
    }
    assert!(!claude.goal_stopped);
}
