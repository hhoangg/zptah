//! The saved list of profiles a Mono may use.
use super::web_setup::{self, Grant, KnownProfile, Refusal};
use super::{profile_shared_with, MonoBrowser};
use serde_json::{json, Value};

fn saved(value: Value) -> MonoBrowser {
    let mut setting: MonoBrowser = serde_json::from_value(value).unwrap();
    setting.normalize();
    setting
}

fn ids(setting: &MonoBrowser) -> Vec<String> {
    setting
        .allowed_profiles()
        .into_iter()
        .map(|p| p.id)
        .collect()
}

fn known() -> Vec<KnownProfile> {
    ["p-one", "p-two", "p-three"]
        .map(|id| KnownProfile {
            id: id.into(),
            name: id.to_uppercase(),
        })
        .into()
}

fn apply(before: &MonoBrowser, params: Value, ticket: bool) -> Result<MonoBrowser, Refusal> {
    let change = web_setup::parse(&params)?;
    web_setup::apply(before, &change, &known(), Grant { ticket })
}

fn two() -> MonoBrowser {
    saved(json!({
        "enabled": true,
        "ardiaProfile": "p-one",
        "ardiaProfiles": [{"id": "p-one", "name": "ONE"}, {"id": "p-two", "name": "TWO"}],
    }))
}

#[test]
fn a_mono_with_one_profile_keeps_it_as_the_only_allowed_one_and_the_default() {
    let setting = saved(json!({
        "enabled": true, "ardiaProfile": "p-one", "ardiaProfileName": "ONE",
    }));
    assert_eq!(ids(&setting), ["p-one"]);
    assert_eq!(setting.ardia_profile, "p-one");
    // Saved in the old keys too, so an older app reads the default.
    let value = serde_json::to_value(&setting).unwrap();
    assert_eq!(value["ardiaProfile"], "p-one");
    assert_eq!(
        value["ardiaProfiles"],
        json!([{"id": "p-one", "name": "ONE"}])
    );
    assert!(ids(&saved(json!({"enabled": true}))).is_empty());
}

#[test]
fn removing_and_allowing_keep_one_default() {
    let mut setting = two();
    setting.disallow_profile("p-one");
    assert_eq!(setting.ardia_profile, "p-two");
    assert_eq!(ids(&setting), ["p-two"]);
    setting.allow_profile("p-one", "ONE");
    assert_eq!(ids(&setting), ["p-two", "p-one"]);
    assert_eq!(two().removed_profiles(&setting), Vec::<String>::new());
    assert_eq!(setting.removed_profiles(&MonoBrowser::default()).len(), 2);
}

#[test]
fn an_old_web_client_that_sets_one_profile_keeps_the_others() {
    let after = apply(&two(), json!({"profileId": "p-three"}), true).unwrap();
    assert_eq!(after.ardia_profile, "p-three");
    assert_eq!(ids(&after), ["p-three", "p-one", "p-two"]);
    assert_eq!(
        apply(&two(), json!({"profileId": "p-two"}), false),
        Err(Refusal::TicketRequired),
        "choosing is still a raise"
    );
}

#[test]
fn a_device_allows_profiles_only_with_a_ticket_and_takes_them_away_without() {
    let all = json!({"allowedProfileIds": ["p-one", "p-two", "p-three"]});
    assert_eq!(
        apply(&two(), all.clone(), false),
        Err(Refusal::TicketRequired)
    );
    assert_eq!(ids(&apply(&two(), all, true).unwrap()).len(), 3);
    let one = apply(&two(), json!({"allowedProfileIds": ["p-one"]}), false).unwrap();
    assert_eq!(ids(&one), ["p-one"]);
    // Taking the default away chooses another one: a raise.
    assert_eq!(
        apply(&two(), json!({"allowedProfileIds": ["p-two"]}), false),
        Err(Refusal::TicketRequired)
    );
    assert_eq!(
        apply(&two(), json!({"allowedProfileIds": ["p-nine"]}), true),
        Err(Refusal::UnknownProfile)
    );
    assert!(apply(&two(), json!({"allowedProfileIds": []}), true).is_err());
    assert!(apply(
        &two(),
        json!({"allowedProfileIds": ["p-one"], "profileId": "p-two"}),
        true
    )
    .is_err());
    assert_eq!(
        web_setup::view(&two())["allowedProfileIds"],
        json!(["p-one", "p-two"])
    );
}

#[test]
fn monos_that_may_use_a_common_profile_are_named_as_sharing_it() {
    let mono = |id: &str, browser: MonoBrowser| crate::mono::Mono {
        id: id.into(),
        name: id.into(),
        browser: Some(browser),
        ..Default::default()
    };
    let other = saved(json!({"enabled": true, "ardiaProfile": "p-two"}));
    let monos = [mono("a", two()), mono("b", other)];
    assert_eq!(profile_shared_with(&monos, "a").len(), 1);
}
