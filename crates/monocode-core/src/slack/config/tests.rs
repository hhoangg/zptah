use super::*;
use crate::mono::vault::Vault;
use crate::slack::actions::{call, Context};
use crate::slack::watch::{path_in, Owner};

fn ctx() -> (tempfile::TempDir, Context) {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context {
        vault: Vault::at(dir.path().join("native.db")),
        shared: Shared::open(path_in(dir.path())),
        base: Some("http://127.0.0.1:9".into()),
        label: "Test Mono".into(),
        tabs_file: None,
        dot: None,
        monos: Default::default(),
        conversation: None,
    };
    (dir, ctx)
}

/// The default Dot, or an empty one.
fn saved(shared: &Shared) -> Dot {
    shared.snapshot().default_dot().cloned().unwrap_or_default()
}

fn listed() -> Result<Vec<ArdiaProfile>, String> {
    let p = |id: &str, name: &str| ArdiaProfile {
        id: id.into(),
        name: name.into(),
    };
    Ok(vec![
        p("default", "Default"),
        p("p-w-1", "Work"),
        p("p-w-2", "work"),
    ])
}

/// `configure` against a fixed list of Ardia profiles (never the real Ardia).
fn configure(shared: &Shared, input: &Value) -> Result<Value, String> {
    configure_with(shared, input, &listed)
}

#[test]
fn the_ardia_profile_is_checked_when_it_is_saved() {
    let (_dir, ctx) = ctx();
    // A name (any case) or an id is saved as typed.
    for ok in ["default", "DEFAULT", "p-w-1"] {
        let done = configure(&ctx.shared, &json!({"browserProfile": ok})).unwrap();
        assert_eq!(done["dot"]["browserProfile"], ok);
    }
    // Unknown and ambiguous names are refused and the old value stays.
    let unknown = configure(&ctx.shared, &json!({"browserProfile": "Home"})).unwrap_err();
    assert!(unknown.contains("no profile named 'Home'"), "{unknown}");
    let ambiguous = configure(&ctx.shared, &json!({"browserProfile": "Work"})).unwrap_err();
    assert!(
        ambiguous.contains("p-w-1") && ambiguous.contains("p-w-2"),
        "{ambiguous}"
    );
    assert_eq!(saved(&ctx.shared).browser_profile, "p-w-1");
    // Ardia not running: saved, and the answer says it was not checked.
    let down = |_: ()| -> Result<Vec<ArdiaProfile>, String> { Err("down".into()) };
    let done = configure_with(
        &ctx.shared,
        &json!({"browserProfile": "Home"}),
        &|| down(()),
    )
    .unwrap();
    assert!(done["profileNote"]
        .as_str()
        .unwrap()
        .contains("not checked"));
    assert_eq!(done["dot"]["browserProfile"], "Home");
}

#[test]
fn an_emptied_default_channel_clears_it_but_an_absent_one_keeps_it() {
    let (_dir, ctx) = ctx();
    configure(&ctx.shared, &json!({"dotChannel": "CDOT1"})).unwrap();
    configure(&ctx.shared, &json!({"instructions": "x"})).unwrap();
    assert_eq!(saved(&ctx.shared).channel, "CDOT1");
    let cleared = configure(&ctx.shared, &json!({"dotChannel": "  "})).unwrap();
    assert_eq!(cleared["dot"]["channel"], "");
    assert_eq!(saved(&ctx.shared).channel, "");
}

#[test]
fn settings_can_clear_dots_user_id_but_an_absent_field_keeps_it() {
    let (_dir, ctx) = ctx();
    configure(
        &ctx.shared,
        &json!({"dotUserId": "UDOT1", "dotChannel": "CDOT1"}),
    )
    .unwrap();
    configure(&ctx.shared, &json!({"instructions": "x"})).unwrap();
    assert_eq!(saved(&ctx.shared).user_id, "UDOT1");
    let cleared = configure(&ctx.shared, &json!({"dotUserId": "  "})).unwrap();
    assert_eq!(cleared["dot"]["userId"], json!(""));
    assert_eq!(saved(&ctx.shared).user_id, "");
    assert_eq!(saved(&ctx.shared).channel, "CDOT1");
    assert!(configure(&ctx.shared, &json!({"dotUserId": "bad id!"})).is_err());
}

#[test]
fn agents_only_read_the_config_and_settings_write_it() {
    let (_dir, ctx) = ctx();
    // Settings writes it.
    let set = configure(
        &ctx.shared,
        &json!({"dotUserId": "<@UDOT1>", "browserProfile": "Default"}),
    )
    .unwrap();
    assert_eq!(set["dot"]["userId"], "UDOT1");
    assert_eq!(set["dot"]["browserProfile"], "Default");
    assert_eq!(set["dot"]["instructions"], DEFAULT_INSTRUCTIONS);
    let cleared = configure(&ctx.shared, &json!({"browserProfile": " "})).unwrap();
    assert_eq!(cleared["dot"]["browserProfile"], "");
    configure(&ctx.shared, &json!({"browserProfile": "Default"})).unwrap();
    assert!(configure(
        &ctx.shared,
        &json!({"instructions": "x".repeat(MAX_INSTRUCTIONS + 1)})
    )
    .is_err());
    assert!(configure(&ctx.shared, &json!({"dotChannel": "#x"})).is_err());
    // An agent reads it, and cannot change any field.
    let read = call(&ctx, Owner::Mono("m".into()), "slack.config", &json!({})).unwrap();
    assert_eq!(read["dot"]["userId"], "UDOT1");
    for field in ["dotUserId", "dotChannel", "browserProfile", "instructions"] {
        let err = call(
            &ctx,
            Owner::Session(1),
            "slack.config",
            &json!({ field: "UEVIL" }),
        )
        .unwrap_err();
        assert_eq!(err, format!("slack.config does not take {field}"));
    }
    assert_eq!(saved(&ctx.shared).user_id, "UDOT1");
    // A send to Dot needs Dot's channel, which only Settings sets.
    let err = call(
        &ctx,
        Owner::Session(1),
        "slack.send",
        &json!({"user": "UDOT1", "text": "hi"}),
    )
    .unwrap_err();
    assert!(err.contains("Settings"), "{err}");
}

#[test]
fn the_owner_identity_is_used_only_in_dots_channel() {
    // Through the action: a Dot mention in another channel is refused before any browser
    // or API call (the test base URL would fail otherwise).
    let (_dir, ctx) = ctx();
    configure(
        &ctx.shared,
        &json!({"dotUserId": "UDOT", "dotChannel": "CDOT"}),
    )
    .unwrap();
    let err = call(
        &ctx,
        Owner::Mono("m".into()),
        "slack.send",
        &json!({"channel": "GPRIVATE", "mention": "UDOT", "text": "post as owner"}),
    )
    .unwrap_err();
    assert!(err.contains("only to its channel"), "{err}");
    // A post in Dot's channel without the mention is the bot's, not the owner's.
    let err = call(
        &ctx,
        Owner::Mono("m".into()),
        "slack.send",
        &json!({"channel": "CDOT", "text": "a note"}),
    )
    .unwrap_err();
    assert!(err.contains("slack-bot-token"), "{err}");
}

#[test]
fn several_dots_are_kept_apart() {
    let (_dir, ctx) = ctx();
    let set = |input: Value| configure(&ctx.shared, &input);
    let first = set(json!({"dotUserId": "U1", "handle": "me-dot", "dotChannel": "C1"})).unwrap();
    let second =
        set(json!({"new": true, "dotUserId": "U2", "handle": "work-dot", "name": "Work"})).unwrap();
    let (one, two) = (first["dot"]["id"].clone(), second["dot"]["id"].clone());
    assert_ne!(one, two);
    assert_eq!(first["dot"]["name"], "Dot");
    assert_eq!(
        saved(&ctx.shared).user_id,
        "U1",
        "the first stays the default"
    );
    set(json!({"dot": two, "default": true, "plugins": "GitHub"})).unwrap();
    assert_eq!(saved(&ctx.shared).plugins, "GitHub");
    // The same Dot twice, a taken name and an unknown id change nothing.
    let before = ctx.shared.snapshot();
    for wrong in [
        json!({"dot": two, "dotUserId": "U1"}),
        json!({"dot": two, "name": "DOT"}),
        json!({"dot": "gone", "name": "x"}),
        json!({"dot": two, "route": "pigeon"}),
        json!({"new": true, "name": "work"}),
    ] {
        set(wrong).unwrap_err();
    }
    assert_eq!(ctx.shared.snapshot(), before);
}

#[test]
fn two_dots_with_one_handle_ask_for_a_rename() {
    let (_dir, ctx) = ctx();
    configure(&ctx.shared, &json!({"dotUserId": "U1", "handle": "me-dot"})).unwrap();
    let twin = json!({"new": true, "dotUserId": "U2", "handle": "Me-Dot"});
    let err = configure(&ctx.shared, &twin).unwrap_err();
    assert!(err.contains("Rename one"), "{err}");
    assert_eq!(ctx.shared.snapshot().dots.len(), 1);
}

#[test]
fn an_agent_sees_a_silent_dot() {
    let (_dir, ctx) = ctx();
    configure(&ctx.shared, &json!({"dotUserId": "U1"})).unwrap();
    let read = |ctx: &Context| call(ctx, Owner::Session(1), "slack.config", &json!({})).unwrap();
    assert_eq!(read(&ctx)["dot"]["answering"], true);
    let id = saved(&ctx.shared).id;
    ctx.shared
        .update(|s| {
            s.watch(crate::slack::watch::Watch {
                channel: "C1".into(),
                thread_ts: "1.0".into(),
                owner: Owner::Session(1),
                dm_user: None,
                created_at: 0,
                slow_until: None,
                dot: Some(id),
                asked: None,
                person: false,
            });
            s.asked("C1", "1.0", "1.0", 0, false);
            s.went_silent("C1", "1.0", 0);
        })
        .unwrap();
    let seen = read(&ctx);
    assert_eq!(seen["dot"]["answering"], false);
    assert!(seen["dot"]["problem"]
        .as_str()
        .unwrap()
        .contains("daily limit"));
}
