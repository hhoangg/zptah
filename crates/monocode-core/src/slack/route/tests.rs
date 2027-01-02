use super::*;
use crate::slack::dots::ANSWER_SECS;
use crate::slack::watch::{path_in, Shared, State};
use std::cell::RefCell;

fn dot() -> Dot {
    Dot {
        id: "d1".into(),
        name: "Coder".into(),
        user_id: "UDOT".into(),
        channel: "CDOT".into(),
        ..Dot::default()
    }
}

fn outgoing<'a>(dot: &'a Dot, thread_ts: Option<&'a str>) -> Outgoing<'a> {
    Outgoing {
        channel: "CDOT",
        thread_ts,
        body: "do it",
        dot,
    }
}

struct Fake<'a> {
    name: &'static str,
    result: Result<Sent, Failed>,
    log: &'a RefCell<Vec<&'static str>>,
}

impl Route for Fake<'_> {
    fn via(&self) -> &'static str {
        self.name
    }
    fn send(&self, _: &Outgoing) -> Result<Sent, Failed> {
        self.log.borrow_mut().push(self.name);
        self.result.clone()
    }
}

fn sent(slow: bool) -> Sent {
    Sent {
        ts: "2.0".into(),
        mentioned: !slow,
        slow,
    }
}

#[test]
fn the_next_route_is_tried_only_when_nothing_was_sent() {
    let dot = dot();
    let log = RefCell::new(Vec::new());
    let run = |first: Result<Sent, Failed>| {
        log.borrow_mut().clear();
        let first = Fake {
            name: "browser",
            result: first,
            log: &log,
        };
        let second = Fake {
            name: "bot",
            result: Ok(sent(true)),
            log: &log,
        };
        deliver(&[&first, &second], &outgoing(&dot, None))
    };
    assert_eq!(run(Ok(sent(false))).unwrap().via, "browser");
    assert_eq!(*log.borrow(), ["browser"]);

    let by_bot = run(Err(Failed::NotSent("Ardia is off.".into()))).unwrap();
    assert_eq!(by_bot.via, "bot");
    assert_eq!(by_bot.before.as_deref(), Some("Ardia is off."));
    assert_eq!(*log.borrow(), ["browser", "bot"]);

    // It may be in Slack: the bot never repeats it.
    assert_eq!(
        run(Err(Failed::Unclear("maybe".into()))).unwrap_err(),
        "maybe"
    );
    assert_eq!(*log.borrow(), ["browser"]);

    let none = Fake {
        name: "browser",
        result: Err(Failed::NotSent("off".into())),
        log: &log,
    };
    let err = deliver(&[&none], &outgoing(&dot, None)).unwrap_err();
    assert!(err.starts_with("Nothing was sent: off"), "{err}");
}

#[test]
fn the_answer_says_how_it_went() {
    let dot = dot();
    let say = |sent: Sent, before: Option<&str>, thread: Option<&str>| {
        let delivery = Delivery {
            via: "x",
            sent,
            before: before.map(str::to_owned),
        };
        answer(&delivery, &outgoing(&dot, thread), "1.0")
    };
    let note = |v: &Value| v["note"].as_str().unwrap_or_default().to_owned();
    let plain = Sent {
        mentioned: false,
        ..sent(false)
    };
    assert!(note(&say(plain.clone(), None, Some("1.0"))).contains("is expected"));
    assert!(note(&say(plain, None, None)).contains("may not answer"));
    let good = say(sent(false), None, None);
    assert_eq!(good["note"], Value::Null);
    assert_eq!(good["dot"], "Coder");
    let slow = say(sent(true), Some("Ardia is off."), None);
    assert_eq!(slow["slow"], true);
    assert_eq!(slow["browserError"], "Ardia is off.");
    let text = note(&slow);
    assert!(text.contains("does not answer messages of a bot"), "{text}");
}

#[test]
fn two_profiles_type_at_the_same_time_and_one_profile_does_not() {
    let (a, b) = (profile_lock("route-test-a"), profile_lock("route-test-b"));
    let _typing = a.lock().unwrap();
    assert!(turn_by(&b, Instant::now()).is_some());
    assert!(turn_by(&profile_lock("route-test-a"), Instant::now()).is_none());
}

/// Slack on a local port: answers each request by its method, and keeps the methods asked.
fn slack(answers: Vec<(&'static str, Value)>) -> (String, Arc<Mutex<Vec<String>>>) {
    crate::slack::test_server::serve(answers)
}

fn ctx(base: String) -> (tempfile::TempDir, Context) {
    let dir = tempfile::tempdir().unwrap();
    let vault = crate::mono::vault::Vault::at(dir.path().join("native.db"));
    crate::slack::test_server::add_bot_token(&vault);
    let ctx = Context {
        vault,
        shared: Shared::open(path_in(dir.path())),
        base: Some(base),
        label: "Infra".into(),
        tabs_file: None,
        dot: None,
        monos: Default::default(),
        conversation: None,
    };
    (dir, ctx)
}

#[test]
fn the_bot_route_posts_once_and_the_thread_is_the_dots() {
    let (base, asked) = slack(vec![(
        "chat.postMessage",
        json!({"ok":true,"channel":"CDOT","ts":"5.0"}),
    )]);
    let (_dir, ctx) = ctx(base);
    ctx.shared
        .update(|s| {
            s.dots = vec![Dot {
                route: RouteChoice::Bot,
                ..dot()
            }]
        })
        .unwrap();
    let owner = crate::slack::watch::Owner::Mono("m".into());
    let sent =
        crate::slack::actions::call(&ctx, owner, "slack.send", &json!({"text": "Fix CI"})).unwrap();
    assert_eq!(
        (sent["via"].as_str(), sent["threadTs"].as_str()),
        (Some("bot"), Some("5.0"))
    );
    assert_eq!(*asked.lock().unwrap(), ["chat.postMessage"]);
    let state: State = ctx.shared.snapshot();
    assert_eq!(state.watches[0].dot.as_deref(), Some("d1"));
    let due = state.watches[0].asked.as_ref().unwrap().answer_by.unwrap();
    assert!(due > now() + ANSWER_SECS, "the recurring task is slow");
}

#[test]
fn a_bot_post_that_failed_is_not_tried_by_another_route() {
    let (base, asked) = slack(vec![(
        "chat.postMessage",
        json!({"ok":false,"error":"internal_error"}),
    )]);
    let (_dir, ctx) = ctx(base);
    let dot = Dot {
        route: RouteChoice::Bot,
        ..dot()
    };
    let client = ctx.client_for(crate::slack::bot_token(&ctx.vault).unwrap());
    send(&ctx, &client, &outgoing(&dot, None)).unwrap_err();
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn the_owner_types_only_in_the_dots_channel() {
    let dot = dot();
    assert_eq!(dot_channel(None, &dot).unwrap(), "CDOT");
    assert_eq!(dot_channel(Some("CDOT"), &dot).unwrap(), "CDOT");
    let err = dot_channel(Some("GPRIVATE"), &dot).unwrap_err();
    assert!(err.contains("only to its channel CDOT"), "{err}");
    assert!(dot_channel(None, &Dot::default()).is_err());
}

#[test]
fn a_send_waits_for_its_turn_only_until_its_deadline() {
    let lock = Mutex::new(());
    let other = lock.lock().unwrap();
    assert!(turn_by(&lock, Instant::now()).is_none());
    drop(other);
    assert!(turn_by(&lock, Instant::now()).is_some());
}

#[test]
fn the_bot_fallback_never_repeats_the_mono_tag() {
    assert_eq!(
        fallback_text("[Mono Infra] Fix CI\n\nGo.", "UDOT"),
        "[Mono Infra] <@UDOT> Fix CI\n\nGo."
    );
    assert_eq!(fallback_text("again", "UDOT"), "[Mono] <@UDOT> again");
}
