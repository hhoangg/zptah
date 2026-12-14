use super::*;
use crate::mono::autonomy::{decide, Caller, Decision, Intent};
use crate::mono::files;
use serde_json::json;

fn root() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn the_playbook_block_is_bounded_and_says_the_mono_cannot_change_it() {
    assert_eq!(section("  \n"), "");
    let block = section("# Steps\n1. Watch zptah PRs");
    assert!(block.contains("<playbook>") && block.contains("1. Watch zptah PRs"));
    assert!(block.contains("You cannot change it"));
    assert!(!block.contains("playbook.read.]"));
    let long = "é".repeat(CONTEXT_MAX_BYTES);
    let block = section(&long);
    assert!(block.contains("read the rest with playbook.read"));
    assert!(block.len() < CONTEXT_MAX_BYTES + 600);
}

#[test]
fn the_playbook_is_loaded_with_the_mono_files() {
    let dir = root();
    files::save(
        dir.path(),
        "m1",
        None,
        files::PLAYBOOK_FILE,
        "# Steps\n",
        None,
    )
    .unwrap();
    let loaded = files::load(dir.path(), "m1", None).unwrap();
    assert_eq!(loaded.playbook, "# Steps\n");
    assert_eq!(loaded.playbook_hash, files::content_hash("# Steps\n"));
}

#[test]
fn the_nightly_check_is_off_by_default_and_toggles_one_fixed_habit() {
    let dir = root();
    assert!(!nightly_on(&habits::load(dir.path(), "m1").unwrap()));
    assert!(set_nightly(dir.path(), "m1", true, 1_783_684_800_000).unwrap());
    // Turning it on twice keeps one habit.
    assert!(set_nightly(dir.path(), "m1", true, 1_783_684_800_000).unwrap());
    let all = habits::load(dir.path(), "m1").unwrap();
    assert_eq!(all.iter().filter(|h| h.id == NIGHTLY_ID).count(), 1);
    let habit = all.iter().find(|h| h.id == NIGHTLY_ID).unwrap();
    assert_eq!(habit.name, NIGHTLY_NAME);
    assert_eq!(habit.schedule.time, NIGHTLY_TIME);
    assert!(habit.instructions.contains("NOTHING_TO_REPORT"));
    assert!(habit.instructions.contains("usage.recent"));
    assert!(!set_nightly(dir.path(), "m1", false, 1_783_684_800_000).unwrap());
    assert!(habits::load(dir.path(), "m1").unwrap().is_empty());
}

#[test]
fn the_nightly_check_reads_but_changes_nothing_whatever_the_mono_allows() {
    let autonomy = nightly_autonomy();
    let intent = Intent::default();
    for action in [
        "sessions.send",
        "habits.add",
        "terminals.send",
        "cloud.stop",
    ] {
        assert!(
            matches!(
                decide(action, &json!({}), &autonomy, &intent, Caller::Unattended),
                Decision::Refuse(_)
            ),
            "{action}"
        );
    }
    for action in [
        "board.list",
        "sessions.list",
        "usage.recent",
        "playbook.read",
    ] {
        assert_eq!(
            decide(action, &json!({}), &autonomy, &intent, Caller::Unattended),
            Decision::Allow,
            "{action}"
        );
    }
}

#[test]
fn tokens_are_summed_from_reported_turns_since_a_time() {
    let blocks = vec![
        json!({"startedAt": 100, "turnMetrics": {"inputTokens": 10, "outputTokens": 5, "cacheReadTokens": 100, "cacheWriteTokens": 1}}),
        json!({"sentAt": 200, "turnMetrics": {"inputTokens": 1, "outputTokens": 1}}),
        json!({"startedAt": 50, "turnMetrics": {"inputTokens": 999, "outputTokens": 999}}),
        json!({"startedAt": 300}),
        json!({"turnMetrics": {"inputTokens": 7}}),
    ];
    let sum = sum_blocks(&blocks, 100);
    assert_eq!(
        sum,
        Tokens {
            turns: 2,
            input_tokens: 11,
            output_tokens: 6,
            cache_read_tokens: 100,
            cache_write_tokens: 1,
        }
    );
}

#[test]
fn usage_lists_the_heaviest_sessions_first_and_skips_idle_ones() {
    let small = Tokens {
        turns: 1,
        input_tokens: 10,
        output_tokens: 1,
        ..Tokens::default()
    };
    let big = Tokens {
        turns: 3,
        input_tokens: 5_000,
        output_tokens: 200,
        ..Tokens::default()
    };
    let reply = usage_json(
        24,
        &[
            (1, "Mono chat".into(), "chat", small),
            (2, "Fix CI".into(), "started", big),
            (3, "Idle".into(), "started", Tokens::default()),
        ],
    );
    let sessions = reply["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0]["sessionId"], 2);
    assert_eq!(sessions[0]["role"], "started");
    assert_eq!(reply["total"]["inputTokens"], 5_010);
    assert_eq!(reply["total"]["turns"], 4);
    assert_eq!(reply["hours"], 24);
}

#[test]
fn only_the_nightly_check_starts_read_only() {
    use crate::agent::AccessMode::*;
    assert_eq!(run_access(NIGHTLY_ID, false, Supervised), ReadOnly);
    // Even when it was inherited as something wider, or flagged as triage.
    assert_eq!(run_access(NIGHTLY_ID, false, FullAccess), ReadOnly);
    assert_eq!(run_access(NIGHTLY_ID, true, FullAccess), ReadOnly);
    // Other habit runs keep full access; a triage run keeps what it inherited.
    assert_eq!(run_access("morning-digest", false, Supervised), FullAccess);
    assert_eq!(run_access("heartbeat", true, Supervised), Supervised);
}

#[test]
fn only_the_nightly_check_runs_without_the_browser() {
    use crate::mono::{browser::MonoBrowser, Roster};
    let mut mono = Roster::default().create(vec!["/p".into()]).clone();
    mono.browser = Some(MonoBrowser::default());
    mono.autonomy.level = crate::mono::autonomy::Level::Act;
    let nightly = run_mono(NIGHTLY_ID, mono.clone());
    assert!(nightly.browser.is_none());
    // The prompt names the level the gate holds the run at, not the Mono's own.
    assert_eq!(
        nightly.autonomy.level,
        crate::mono::autonomy::Level::Observe
    );
    let other = run_mono("morning-digest", mono);
    assert!(other.browser.is_some());
    assert_eq!(other.autonomy.level, crate::mono::autonomy::Level::Act);
    assert!(run_isolates_mcp(NIGHTLY_ID));
    assert!(!run_isolates_mcp("morning-digest"));
    assert!(!run_isolates_mcp("heartbeat"));
}

#[test]
fn the_nightly_text_does_not_send_the_run_to_tools_it_lacks() {
    assert!(NIGHTLY_INSTRUCTIONS.contains("read-only access"));
    assert!(!NIGHTLY_INSTRUCTIONS.contains("with the tools you have"));
    assert!(NIGHTLY_INSTRUCTIONS.contains("could not check"));
}
