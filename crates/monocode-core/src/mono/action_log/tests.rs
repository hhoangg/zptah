use super::*;
use crate::store::Store;
use serde_json::json;

fn store() -> Store {
    Store::open(std::path::Path::new(":memory:")).unwrap()
}

fn intent() -> Intent {
    Intent {
        why: Some("CI failed on the lint step".into()),
        based_on: Some("run 42 log".into()),
        task: Some("review fixes".into()),
    }
}

#[test]
fn an_entry_says_what_why_based_on_what_and_masks_secrets() {
    // Fake values only: built so no real-looking token sits in the source.
    let token = concat!("ghp_", "FAKE", "000000000000000000000000000000");
    let input =
        json!({"sessionId": 7, "prompt": format!("Fix the lint and push with GH_TOKEN={token}")});
    let entry = Entry::new(
        5,
        "m1",
        3,
        "sessions.send",
        &input,
        Level::Act,
        &intent(),
        None,
    );
    assert!(
        entry.what.starts_with("send a message to session 7: "),
        "{}",
        entry.what
    );
    assert!(!entry.what.contains(token), "{}", entry.what);
    assert_eq!(entry.why.as_deref(), Some("CI failed on the lint step"));
    assert_eq!(entry.based_on.as_deref(), Some("run 42 log"));
    assert_eq!(entry.task.as_deref(), Some("review fixes"));
    assert_eq!(entry.class, "sessions");
    let done = entry.clone().finished(9, &Ok(json!({"sent": true})));
    assert_eq!((done.outcome, done.at), (Outcome::Done, 9));
    assert_eq!(done.result.as_deref(), Some("{\"sent\":true}"));
    let failed = entry.finished(9, &Err(format!("refused: {token}")));
    assert_eq!(failed.outcome, Outcome::Failed);
    assert!(!failed.result.unwrap().contains(token));
}

#[test]
fn reads_are_not_logged_and_own_changes_are() {
    assert!(!logged("sessions.list"));
    assert!(!logged("board.list"));
    assert!(logged("sessions.start"));
    assert!(logged("memory.add"));
    assert!(logged("future.action"));
    assert_eq!(class_of("memory.add"), "own");
    assert_eq!(class_of("future.action"), "none");
}

#[test]
fn the_store_appends_reads_newest_first_and_filters() {
    let store = store();
    let base = Entry::new(
        1,
        "m1",
        3,
        "habits.add",
        &json!({"name": "Digest"}),
        Level::Propose,
        &Intent::default(),
        None,
    );
    store
        .mono_action_append(&base.clone().with(1, Outcome::Waiting))
        .unwrap();
    let mut approved = base.clone().finished(2, &Ok(json!({})));
    approved.approver = Some(Approver::Computer);
    approved.approved_at = Some(2);
    store.mono_action_append(&approved).unwrap();
    store
        .mono_action_append(
            &Entry::new(
                3,
                "m1",
                3,
                "terminals.send",
                &json!({"text": "ls"}),
                Level::Observe,
                &Intent::default(),
                None,
            )
            .with(3, Outcome::Refused),
        )
        .unwrap();
    store
        .mono_action_append(
            &Entry::new(
                4,
                "m2",
                9,
                "habits.add",
                &json!({}),
                Level::Act,
                &Intent::default(),
                None,
            )
            .with(4, Outcome::Done),
        )
        .unwrap();

    let all = store
        .mono_actions(
            "m1",
            &Filter {
                limit: 50,
                ..Filter::default()
            },
        )
        .unwrap();
    assert_eq!(all.iter().map(|e| e.at).collect::<Vec<_>>(), vec![3, 2, 1]);
    assert!(all.iter().all(|e| e.mono_id == "m1" && e.seq > 0));
    assert_eq!(all[1].approver, Some(Approver::Computer));

    let habits = store
        .mono_actions(
            "m1",
            &Filter {
                class: Some("habits".into()),
                limit: 50,
                ..Filter::default()
            },
        )
        .unwrap();
    assert_eq!(habits.len(), 2);
    let refused = store
        .mono_actions(
            "m1",
            &Filter {
                outcome: Some(Outcome::Refused),
                limit: 50,
                ..Filter::default()
            },
        )
        .unwrap();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].action, "terminals.send");
    let page = store
        .mono_actions(
            "m1",
            &Filter {
                before: Some(all[0].seq),
                limit: 1,
                ..Filter::default()
            },
        )
        .unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].at, 2);
}

#[test]
fn filters_are_read_strictly() {
    let filter = Filter::from_params(
        &json!({"class": "terminals", "outcome": "refused", "before": 9, "limit": 1000}),
    )
    .unwrap();
    assert_eq!(filter.class.as_deref(), Some("terminals"));
    assert_eq!(filter.outcome, Some(Outcome::Refused));
    assert_eq!(filter.before, Some(9));
    assert_eq!(filter.limit, PAGE_MAX);
    assert_eq!(Filter::from_params(&json!({})).unwrap().limit, PAGE_DEFAULT);
    for bad in [
        json!({"class": "payments"}),
        json!({"outcome": "approved"}),
        json!({"before": -1}),
        json!({"limit": 0}),
    ] {
        assert!(Filter::from_params(&bad).is_err(), "{bad}");
    }
}

#[test]
fn a_page_names_its_rows_and_the_filters() {
    let mut entry = Entry::new(
        1,
        "m1",
        3,
        "habits.add",
        &json!({}),
        Level::Propose,
        &Intent::default(),
        Some("no-deletion"),
    )
    .with(1, Outcome::Declined);
    entry.card = Some("abc".into());
    let page = page_json(&[entry], 50);
    let row = &page["entries"][0];
    assert_eq!(row["outcome"], "declined");
    assert_eq!(row["outcomeLabel"], "Declined");
    assert_eq!(row["level"], "propose");
    assert_eq!(row["classLabel"], "Habits");
    assert_eq!(row["rule"], "no-deletion");
    assert!(row["ruleTitle"].as_str().is_some_and(|t| !t.is_empty()));
    assert_eq!(page["more"], false);
    assert!(page["classes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["id"] == "own"));
    assert_eq!(
        page["outcomes"].as_array().unwrap().len(),
        Outcome::ALL.len()
    );
}

#[test]
fn what_is_typed_into_a_terminal_is_never_copied() {
    // A password at a prompt has no shape any pattern recognises.
    let typed = "hunter2-correct-horse";
    let entry = Entry::new(
        1,
        "m1",
        3,
        "terminals.send",
        &json!({"text": typed}),
        Level::Act,
        &Intent::default(),
        None,
    );
    assert!(!entry.what.contains(typed), "{}", entry.what);
    assert!(entry.what.contains("21 characters"), "{}", entry.what);
}

#[test]
fn a_refusal_is_masked_and_clipped_like_any_text() {
    let token = concat!("ghp_", "FAKE", "000000000000000000000000000000");
    let entry = Entry::new(
        1,
        "m1",
        3,
        "habits.add",
        &json!({}),
        Level::Observe,
        &Intent::default(),
        None,
    )
    .refused(2, &format!("{token} {}", "x".repeat(1000)));
    assert_eq!(entry.outcome, Outcome::Refused);
    let result = entry.result.unwrap();
    assert!(
        !result.contains(token) && result.chars().count() <= 301,
        "{result}"
    );
}

fn row(seq: i64) -> Entry {
    let mut entry = Entry::new(
        seq as u64,
        "m1",
        3,
        "habits.add",
        &json!({}),
        Level::Act,
        &Intent::default(),
        None,
    );
    entry.seq = seq;
    entry
}

fn seqs(entries: &[Entry]) -> Vec<i64> {
    entries.iter().map(|e| e.seq).collect()
}

#[test]
fn rereading_the_newest_page_keeps_the_older_pages_already_shown() {
    let old: Vec<Entry> = (1..=8).rev().map(row).collect();
    // Two new rows arrived; the newest page of 4 reaches back to 7.
    let newest: Vec<Entry> = (7..=10).rev().map(row).collect();
    assert_eq!(
        seqs(&merge_newest(old.clone(), newest)),
        [10, 9, 8, 7, 6, 5, 4, 3, 2, 1]
    );
    // More arrived than a page holds: the gap is not guessed at.
    let far: Vec<Entry> = (20..=23).rev().map(row).collect();
    assert_eq!(seqs(&merge_newest(old.clone(), far)), [23, 22, 21, 20]);
    // Nothing new: the same rows.
    let same: Vec<Entry> = (5..=8).rev().map(row).collect();
    assert_eq!(seqs(&merge_newest(old, same)), [8, 7, 6, 5, 4, 3, 2, 1]);
    assert!(merge_newest(vec![row(1)], Vec::new()).is_empty());
}

#[test]
fn a_session_call_held_by_cloud_is_logged_under_cloud() {
    let mut levels = autonomy::Autonomy::default();
    levels.classes.insert(autonomy::Class::Sessions, Level::Act);
    levels
        .classes
        .insert(autonomy::Class::Cloud, Level::Propose);
    let input =
        json!({"project": "/p", "prompt": "x", "target": {"kind": "sandbox", "instance": "new"}});
    let (class, level) = autonomy::level_of("sessions.start", &input, &levels, &intent());
    assert_eq!(level, Level::Propose);
    let entry =
        Entry::new(5, "m1", 3, "sessions.start", &input, level, &intent(), None).held_by(class);
    assert_eq!(entry.class, autonomy::Class::Cloud.id());
    assert_eq!(entry.level, Level::Propose);
}
