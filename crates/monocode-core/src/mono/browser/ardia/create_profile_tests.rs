//! `controller/create_profile.rs`: making a new Ardia profile. Fake `ardia` only.
use super::tests::*;
use serde_json::{json, Value};

/// The parameters of every `profiles.create` that reached the fake.
fn sent(r: &Rig) -> Vec<Value> {
    r.runner
        .lock()
        .calls
        .iter()
        .filter(|c| c.get(1).is_some_and(|m| m == "profiles.create"))
        .map(|c| serde_json::from_str(&c[3]).unwrap())
        .collect()
}

fn failing(how: CreateFails) -> Rig {
    let r = rig(true);
    r.runner.lock().create_fails = Some(how);
    r
}

#[test]
fn a_profile_is_made_with_its_trimmed_name_and_nothing_else_so_no_data_is_shared() {
    let r = rig(true);
    let made = r.controller.create_profile("  Second account  ").unwrap();
    assert_eq!(
        (made.id.as_str(), made.name.as_str()),
        ("p-new-1", "Second account")
    );
    // The whole request: in particular never `shareDataWith`.
    assert_eq!(sent(&r), [json!({"name": "Second account"})]);
    assert_eq!(r.runner.count("shareDataWith"), 0);
    assert_eq!(r.runner.count("shareTopApps"), 0);
    assert!(r
        .controller
        .profiles()
        .unwrap()
        .iter()
        .any(|p| p.id == "p-new-1"));
}

#[test]
fn a_name_that_exists_is_refused_whatever_its_case_and_nothing_is_sent() {
    let r = rig(true);
    let error = r.controller.create_profile(" secondary ").unwrap_err();
    assert!(error.contains("'Secondary' already exists"), "{error}");
    assert!(sent(&r).is_empty());
}

#[test]
fn an_empty_too_long_or_multi_line_name_is_refused_without_asking_ardia() {
    let r = rig(true);
    for (name, words) in [
        ("   ", "Enter a name"),
        (&"x".repeat(201), "at most 200"),
        ("a\nb", "control characters"),
    ] {
        let error = r.controller.create_profile(name).unwrap_err();
        assert!(error.contains(words), "{error}");
    }
    assert!(r.runner.calls().is_empty());
}

#[test]
fn an_ardia_without_the_method_is_told_to_update() {
    let r = failing(CreateFails::UnknownMethod);
    let error = r.controller.create_profile("Other").unwrap_err();
    assert!(error.contains("Update Ardia"), "{error}");
}

#[test]
fn a_timeout_after_the_profile_was_made_answers_it_and_a_retry_makes_no_second_one() {
    let r = failing(CreateFails::TimesOutAfterMaking);
    let made = r.controller.create_profile("Other").unwrap();
    assert_eq!(made.id, "p-new-1");
    let error = r.controller.create_profile("Other").unwrap_err();
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(sent(&r).len(), 1);
}

#[test]
fn a_timeout_with_nothing_made_is_a_failure() {
    let r = failing(CreateFails::TimesOut);
    let error = r.controller.create_profile("Other").unwrap_err();
    assert!(
        error.starts_with("Ardia did not make the profile."),
        "{error}"
    );
}

#[test]
fn a_timeout_that_cannot_be_checked_says_it_may_have_been_made() {
    let r = failing(CreateFails::TimesOutAndListFails);
    let error = r.controller.create_profile("Other").unwrap_err();
    assert!(
        error.contains("may or may not have made 'Other'"),
        "{error}"
    );
}

#[test]
fn a_closed_ardia_is_not_started_and_control_off_says_how_to_turn_it_on() {
    let r = rig(false);
    let error = r.controller.create_profile("Other").unwrap_err();
    assert!(error.contains("Ardia is not running."), "{error}");
    assert_eq!(
        r.platform
            .launches
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    let r = rig(true);
    r.runner.lock().control_off = true;
    let error = r.controller.create_profile("Other").unwrap_err();
    assert!(error.contains("Ardia's Control is off."), "{error}");
    assert!(sent(&r).is_empty());
}
