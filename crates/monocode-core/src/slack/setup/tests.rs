use super::*;
use crate::mono::vault::Vault;
use crate::slack::dots::RouteChoice;
use crate::slack::test_server::{add_bot_token, serve};
use crate::slack::watch::{path_in, BotIdentity, Shared};
use serde_json::json;
use std::cell::RefCell;

fn ctx(answers: Vec<(&'static str, Value)>) -> (tempfile::TempDir, Context) {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::at(dir.path().join("native.db"));
    add_bot_token(&vault);
    let shared = Shared::open(path_in(dir.path()));
    shared
        .update(|s| {
            s.identity = Some(BotIdentity {
                user_id: "UBOT".into(),
                team_id: "T1".into(),
                ..BotIdentity::default()
            });
            s.owner_user_id = "UOWN".into();
            s.dots = vec![dot()];
        })
        .unwrap();
    let ctx = Context {
        vault,
        shared,
        base: Some(serve(answers).0),
        label: String::new(),
        tabs_file: None,
        dot: None,
        monos: Default::default(),
        conversation: None,
    };
    (dir, ctx)
}

fn dot() -> Dot {
    Dot {
        id: "d1".into(),
        name: "Coder".into(),
        user_id: "UDOT".into(),
        channel: "C1".into(),
        route: RouteChoice::Bot,
        ..Dot::default()
    }
}

fn user(id: &str, name: &str, bot: bool) -> Value {
    json!({"id": id, "name": name, "is_bot": bot, "profile": {"display_name": name}})
}

#[test]
fn the_dot_is_found_among_the_bots() {
    let gone = json!({"id": "UOLD", "name": "kim-dot", "is_bot": true, "deleted": true});
    let first = json!({"ok": true, "response_metadata": {"next_cursor": "p2"},
        "members": [user("UOWN", "kim", false), user("UBOT", "zptah", true), user("UCI", "buildbot", true), user("UGPT", "ChatGPT", true), gone]});
    let second = json!({"ok": true, "members": [user("UDOT", "kim-dot", true), user("USLACKBOT", "slackbot", false), user("UX", "lan-dot", true)]});
    let (_dir, ctx) = ctx(vec![("users.list", first), ("users.list", second)]);
    let people = people(&ctx, "UOWN").unwrap();
    let ids: Vec<&str> = people.bots.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        ["UDOT", "UX", "UCI"],
        "best first, not our bot, not a deleted one, not the ChatGPT app"
    );
    assert_eq!(people.likely.as_deref(), Some("UDOT"));
    assert_eq!(people.humans.len(), 1);
    assert!(!people.has_twin("UDOT"));
    // It is selected for a new Dot, and never in place of one that was chosen.
    let preselected = people.match_for(&Dot::default()).map(|m| m.id.as_str());
    assert_eq!(preselected, Some("UDOT"));
    assert_eq!(people.match_for(&dot()), None);
}

#[test]
fn two_bots_that_fit_are_not_chosen_for_the_owner() {
    let member = |id: &str, name: &str| Member::of(&user(id, name, true)).unwrap();
    let people = People::sort(vec![member("U1", "a-dot"), member("U2", "b-dot")], "", "");
    assert_eq!(people.likely, None);
    let twins = People::sort(vec![member("U1", "a-dot"), member("U2", "A-dot")], "", "");
    assert!(twins.has_twin("U1"));
    let none = People::sort(vec![member("U1", "buildbot")], "", "");
    assert_eq!(none.likely, None);
}

fn slack_checks(answers: Vec<(&'static str, Value)>, dot: &Dot) -> Vec<Found> {
    let (_dir, ctx) = ctx(answers);
    check_slack(&ctx, Some(dot))
        .into_iter()
        .map(|(_, f)| f)
        .collect()
}

fn me() -> (&'static str, Value) {
    (
        "auth.test",
        json!({"ok": true, "user_id": "UBOT", "user": "zptah", "team": "Acme", "team_id": "T1"}),
    )
}

fn named() -> (&'static str, Value) {
    (
        "users.info",
        json!({"ok": true, "user": {"name": "kim-dot", "profile": {"bot_id": "B1"}}}),
    )
}

#[test]
fn each_step_says_what_is_wrong() {
    // The fake server's token has two scopes only.
    let checks = slack_checks(vec![me()], &dot());
    assert!(checks[0].text().contains("no Slack app"), "{checks:?}");
    assert!(
        checks[1]
            .text()
            .contains("Missing scopes: channels:history"),
        "{checks:?}"
    );
    assert!(matches!(checks[2], Found::Waiting(_)) && matches!(checks[3], Found::Waiting(_)));
    let revoked = ("auth.test", json!({"ok": false, "error": "token_revoked"}));
    let checks = slack_checks(vec![revoked], &dot());
    assert!(checks[1].text().contains("token_revoked"), "{checks:?}");
}

#[test]
fn a_finished_setup_is_done_and_learns_who_the_dot_is() {
    let (_, mut me) = me();
    me["_scopes"] = json!(oauth::BOT_SCOPES.join(","));
    let members = json!({"ok": true, "members": ["UBOT", "UDOT", "UOWN"]});
    let answers = vec![
        ("auth.test", me),
        named(),
        ("conversations.members", members),
    ];
    let (_dir, ctx) = ctx(answers);
    let checks = check_slack(&ctx, Some(&dot()));
    assert!(checks[1..].iter().all(|(_, f)| f.done()), "{checks:?}");
    let learned = ctx.shared.snapshot().dots[0].clone();
    assert_eq!(
        (learned.handle.as_str(), learned.bot_id.as_str()),
        ("kim-dot", "B1")
    );
    // Nobody is known as the owner: replies could not be told apart.
    ctx.shared.update(|s| s.owner_user_id.clear()).unwrap();
    let checks = check_slack(&ctx, Some(&dot()));
    assert!(checks[2].1.text().contains("Choose yourself"), "{checks:?}");
}

#[test]
fn the_channel_needs_all_three() {
    let members =
        |who: &[&str]| vec![("conversations.members", json!({"ok": true, "members": who}))];
    let found = |who: &[&str]| {
        let (_dir, ctx) = ctx(members(who));
        check_channel(&ctx, &dot(), "UBOT")
    };
    assert!(found(&["UBOT", "UDOT", "UOWN"]).done());
    let wrong = found(&["UBOT"]);
    assert!(
        wrong.text().contains("your Dot") && wrong.text().contains("you"),
        "{wrong:?}"
    );
    assert!(!wrong.text().contains("the zptah bot"));
    let shared = found(&["UBOT", "UDOT", "UOWN", "UPAL"]);
    assert!(shared.done() && shared.text().contains("Others are too"));
    let (_dir, ctx) = ctx(vec![(
        "conversations.members",
        json!({"ok": false, "error": "missing_scope", "needed": "groups:read"}),
    )]);
    assert!(
        check_channel(&ctx, &dot(), "UBOT").done(),
        "an older app works on"
    );
}

#[test]
fn a_taken_channel_name_and_a_refused_invite_say_what_to_do() {
    let (_dir, ctx) = ctx(vec![
        (
            "conversations.create",
            json!({"ok": false, "error": "name_taken"}),
        ),
        (
            "conversations.invite",
            json!({"ok": false, "error": "app_cannot_join_channel"}),
        ),
        (
            "conversations.invite",
            json!({"ok": false, "error": "already_in_channel"}),
        ),
    ]);
    let err = create_channel(&ctx).unwrap_err();
    assert!(err.contains("choose it from the list"), "{err}");
    let by_hand = invite(&ctx, &dot()).unwrap().unwrap();
    assert!(
        by_hand.contains("your Dot") && by_hand.contains("/invite"),
        "{by_hand}"
    );
    assert!(
        !by_hand.contains("and you"),
        "being in it already is fine: {by_hand}"
    );
}

#[test]
fn the_status_line_is_the_first_thing_wrong() {
    let ok = || Found::Done("x".into());
    let all = vec![(Step::Browser, ok()), (Step::App, ok())];
    let line = |dot: &Dot, silent, checks: &[(Step, Found)], listening| {
        status_line(dot, silent, checks, listening)
    };
    let automatic = Dot {
        route: RouteChoice::Automatic,
        ..dot()
    };
    assert_eq!(line(&automatic, false, &all, None), (true, "Ready.".into()));
    let (good, text) = line(&automatic, true, &all, None);
    assert!(!good && text.contains("daily limit"), "{text}");
    let unproven = vec![(Step::Browser, Found::Unproven("Check sign-in".into()))];
    assert!(!unproven[0].1.done(), "no green check");
    assert_eq!(line(&automatic, false, &unproven, None).1, "Ready.");
    let off = vec![(Step::Browser, Found::Wrong("Ardia is off".into()))];
    assert_eq!(
        line(&automatic, false, &off, None),
        (false, "Ardia is off".into())
    );
    assert!(
        line(&dot(), false, &off, None).0,
        "a bot-only Dot needs no browser"
    );
    assert!(line(&automatic, false, &all, Some("Off"))
        .1
        .contains("do not arrive: Off"));
    let fell = Dot {
        last_problem: "Ardia is off".into(),
        ..automatic.clone()
    };
    assert!(line(&fell, false, &all, None).1.contains("went by the bot"));
    let (good, text) = line(&fell, true, &all, None);
    assert!(!good && text.contains("ignores those"), "{text}");
    let disabled = Dot {
        enabled: false,
        ..automatic
    };
    assert!(line(&disabled, true, &off, None).1.starts_with("Off"));
}

/// The test question, once no other test of this process has the one turn.
fn ask_in_turn(ctx: &Context, progress: &dyn Fn(&Asked)) -> Result<Asked, String> {
    loop {
        let none = (Duration::ZERO, Duration::ZERO);
        match ask_for(ctx, &dot(), TEST_QUESTION, progress, none) {
            Err(why) if why.contains("already running") => {
                std::thread::sleep(Duration::from_millis(5))
            }
            other => return other,
        }
    }
}

#[test]
fn the_test_ticks_one_by_one_and_no_mono_hears_of_it() {
    let (_dir, ctx) = ctx(vec![(
        "chat.postMessage",
        json!({"ok": true, "channel": "C1", "ts": "5.0"}),
    )]);
    let seen = RefCell::new(Vec::new());
    let progress = |a: &Asked| seen.borrow_mut().push(a.ticks.len());
    let asked = ask_in_turn(&ctx, &progress).unwrap();
    assert_eq!(*seen.borrow(), [1, 2, 3, 4, 5]);
    assert_eq!(
        asked.ticks.iter().map(|(t, _)| *t).collect::<Vec<_>>(),
        Tick::ALL
    );
    assert!(asked.ticks[0].1.is_ok());
    assert!(asked.ticks[3]
        .1
        .as_ref()
        .unwrap_err()
        .contains("Listen for replies"));
    assert!(asked.ticks[4]
        .1
        .as_ref()
        .unwrap_err()
        .contains("does not answer messages of a bot"));
    assert!(ctx.shared.snapshot().watches.is_empty());
}

#[test]
fn the_listener_is_heard_only_in_the_tested_channel() {
    let _one = TESTING.lock().unwrap_or_else(|e| e.into_inner());
    let probe = Probing::start("CPROBE");
    let say = |channel: &str, ts: &str| {
        heard(&Incoming {
            channel: channel.into(),
            ts: ts.into(),
            ..Incoming::default()
        })
    };
    say("COTHER", "7.0");
    assert!(!probe.heard("7.0"));
    say("CPROBE", "7.0");
    assert!(probe.heard("7.0"));
}

#[test]
fn a_picture_comes_only_from_slack() {
    let of = |url: &str| picture_of(&json!({"profile": {"image_48": url}}));
    assert!(of("https://avatars.slack-edge.com/a_48.png").is_some());
    for url in [
        "http://avatars.slack-edge.com/a.png",
        "https://slack-edge.com.evil.example/a.png",
        "http://127.0.0.1/a.png",
        "",
    ] {
        assert_eq!(of(url), None, "{url}");
    }
}

#[test]
fn a_profile_of_another_workspace_is_named() {
    let (_dir, ctx) = ctx(vec![]);
    assert!(same_workspace(&ctx, "T1").is_ok());
    let err = same_workspace(&ctx, "T2").unwrap_err();
    assert!(err.contains("another Slack workspace"), "{err}");
}

#[test]
fn a_sign_in_page_names_no_workspace() {
    use crate::slack::browser_send::team_in;
    let signed_in = team_in("https://app.slack.com/client/T1/C1");
    assert_eq!(signed_in.as_deref(), Some("T1"));
    for address in [
        "https://slack.com/signin",
        "https://app.slack.com/client",
        "https://app.slack.com.evil.example/client/T1",
    ] {
        assert_eq!(team_in(address), None, "{address}");
    }
}

#[test]
fn nobody_who_is_in_the_channel_is_invited() {
    let refused = json!({"ok": false, "error": "missing_scope", "needed": "groups:write"});
    let (_dir, ctx) = ctx(vec![
        (
            "conversations.members",
            json!({"ok": true, "members": ["UBOT", "UOWN", "UDOT"]}),
        ),
        (
            "conversations.members",
            json!({"ok": true, "members": ["UBOT", "UOWN"]}),
        ),
        ("conversations.invite", refused),
    ]);
    assert_eq!(invite(&ctx, &dot()).unwrap(), None);
    let by_hand = invite(&ctx, &dot()).unwrap().unwrap();
    assert!(
        by_hand.contains("your Dot") && !by_hand.contains("you ("),
        "{by_hand}"
    );
}

#[test]
fn an_invite_done_by_hand_is_noticed() {
    let (_dir, ctx) = ctx(vec![
        (
            "conversations.members",
            json!({"ok": true, "members": ["UBOT", "UOWN"]}),
        ),
        (
            "conversations.members",
            json!({"ok": true, "members": ["UBOT", "UOWN", "UDOT"]}),
        ),
    ]);
    assert!(!channel_ready(&ctx, "d1"));
    assert!(channel_ready(&ctx, "d1"));
    assert!(!channel_ready(&ctx, "gone"));
    let missing = [(Step::Channel, Found::Wrong("Not in the channel".into()))];
    assert!(waits_for_invite(Some(&dot()), &missing));
    let no_channel = Dot {
        channel: String::new(),
        ..dot()
    };
    assert!(!waits_for_invite(Some(&no_channel), &missing));
    let done = [(Step::Channel, Found::Done("x".into()))];
    assert!(!waits_for_invite(Some(&dot()), &done));
}

#[test]
fn a_failed_send_shows_in_the_status_line_until_one_works() {
    let (_dir, ctx) = ctx(vec![
        (
            "chat.postMessage",
            json!({"ok": false, "error": "channel_not_found"}),
        ),
        (
            "chat.postMessage",
            json!({"ok": true, "channel": "C1", "ts": "5.0"}),
        ),
    ]);
    let send = || ask_in_turn(&ctx, &|_| {});
    let status = || status_line(&ctx.shared.snapshot().dots[0], false, &[], None);
    assert!(send().is_err());
    let (good, text) = status();
    assert!(!good && text.contains("may not have been sent"), "{text}");
    assert!(text.contains("channel_not_found"), "{text}");
    let moved = json!({"dot": "d1", "dotChannel": "C0123ABCD"});
    crate::slack::config::configure(&ctx.shared, &moved).unwrap();
    assert!(status().0, "the new channel was not tried yet");
    assert!(send().is_ok());
    assert!(status().0);
}
