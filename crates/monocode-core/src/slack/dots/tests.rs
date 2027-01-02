use super::*;
use crate::slack::watch::{load, path_in, save, turn_text, Shared};
use serde_json::{json, Value};

fn dot(id: &str, name: &str, user: &str, channel: &str) -> Dot {
    Dot {
        id: id.into(),
        name: name.into(),
        user_id: user.into(),
        channel: channel.into(),
        ..Dot::default()
    }
}

fn watch(dot: Option<&str>, channel: &str, thread: &str) -> Watch {
    Watch {
        channel: channel.into(),
        thread_ts: thread.into(),
        owner: Owner::Mono("m1".into()),
        dm_user: None,
        created_at: 0,
        slow_until: None,
        dot: dot.map(str::to_owned),
        asked: None,
        person: false,
    }
}

/// Two Dots: "Coder" (the default) and "Writer", each with a thread; and a thread of the bot.
fn state() -> State {
    let mut s = State {
        dots: vec![
            dot("d1", "Coder", "U1", "C1"),
            dot("d2", "Writer", "U2", "C2"),
        ],
        default_dot: "d1".into(),
        owner_user_id: "UOWN".into(),
        ..State::default()
    };
    s.watch(watch(Some("d1"), "C1", "1.0"));
    s.watch(watch(Some("d2"), "C2", "2.0"));
    s.watch(watch(None, "C3", "3.0"));
    s
}

fn msg(user: &str, channel: &str, ts: &str, thread: &str) -> Incoming {
    Incoming {
        channel: channel.into(),
        user: user.into(),
        text: "hi".into(),
        ts: ts.into(),
        thread_ts: Some(thread.into()),
        ..Incoming::default()
    }
}

fn chosen(s: &State, ask: Ask) -> Result<Option<String>, String> {
    Ok(s.choose_dot(&ask)?.map(|d| d.name))
}

fn some(name: &str) -> Result<Option<String>, String> {
    Ok(Some(name.to_owned()))
}

#[test]
fn the_dot_is_chosen_in_order() {
    let s = state();
    // Nothing named: the default, or the Mono's own.
    assert_eq!(chosen(&s, Ask::default()), some("Coder"));
    let mono = |id| Ask {
        mono: Some(id),
        ..Ask::default()
    };
    assert_eq!(chosen(&s, mono("d2")), some("Writer"));
    assert_eq!(chosen(&s, mono("gone")), some("Coder"));
    assert_eq!(chosen(&s, mono(NO_DOT)), Ok(None));
    // A name or an id, and a mention or user, win over the Mono's.
    for named in ["writer", "d2"] {
        let ask = Ask {
            named: Some(named),
            ..mono("d1")
        };
        assert_eq!(chosen(&s, ask), some("Writer"));
    }
    let ask = Ask {
        mention: Some("U2"),
        ..mono("d1")
    };
    assert_eq!(chosen(&s, ask), some("Writer"));
    // A person or a channel: the bot's message, never the default Dot.
    let person = Ask {
        user: Some("UPAL"),
        ..Ask::default()
    };
    assert_eq!(chosen(&s, person), Ok(None));
    let channel = Ask {
        channel: Some("C1"),
        ..Ask::default()
    };
    assert_eq!(chosen(&s, channel), Ok(None));
    let wrong = Ask {
        named: Some("Painter"),
        ..Ask::default()
    };
    let err = chosen(&s, wrong).unwrap_err();
    assert!(err.contains("Coder, Writer"), "{err}");
}

#[test]
fn a_thread_keeps_its_dot() {
    let s = state();
    let thread = Ask {
        channel: Some("C2"),
        thread_ts: Some("2.0"),
        mono: Some("d1"),
        ..Ask::default()
    };
    assert_eq!(chosen(&s, thread), some("Writer"));
    // The channel may be left out.
    let bare = Ask {
        channel: None,
        ..thread
    };
    assert_eq!(chosen(&s, bare), some("Writer"));
    for other in [
        Ask {
            named: Some("Coder"),
            ..thread
        },
        Ask {
            mention: Some("U1"),
            ..thread
        },
    ] {
        let err = chosen(&s, other).unwrap_err();
        assert!(err.contains("belongs to the Dot Writer"), "{err}");
    }
    // Someone else mentioned in it: the bot's message, and the thread stays Writer's.
    let person = Ask {
        mention: Some("UPAL"),
        ..thread
    };
    assert_eq!(chosen(&s, person), Ok(None));
    let mut s = s;
    s.watch(watch(None, "C2", "2.0"));
    assert_eq!(chosen(&s, thread), some("Writer"));
    // A thread nobody watches needs its channel.
    let unknown = Ask {
        thread_ts: Some("9.0"),
        ..Ask::default()
    };
    assert!(chosen(&s, unknown).is_err());
}

#[test]
fn a_dot_that_is_off_or_not_for_this_mono_is_refused() {
    let mut s = state();
    s.dots[1].enabled = false;
    let writer = Ask {
        named: Some("Writer"),
        ..Ask::default()
    };
    assert!(chosen(&s, writer).unwrap_err().contains("is off"));
    // Its replies still arrive.
    assert!(s.route(msg("U2", "C2", "2.1", "2.0")).is_some());
    let none = Ask {
        named: Some("Coder"),
        mono: Some(NO_DOT),
        ..Ask::default()
    };
    assert!(chosen(&s, none).unwrap_err().contains("no Dot"));
}

#[test]
fn a_dot_and_its_owner_are_trusted_only_in_its_own_threads() {
    let mut s = state();
    s.dots[1].owner_user_id = "UOTHEROWNER".into();
    let ok = |s: &State, user: &str, channel: &str, thread: &str| {
        s.trusted_sender(&msg(user, channel, "9.9", thread))
    };
    assert!(ok(&s, "U1", "C1", "1.0") && ok(&s, "U2", "C2", "2.0"));
    assert!(!ok(&s, "U1", "C2", "2.0") && !ok(&s, "U2", "C1", "1.0"));
    assert!(
        !ok(&s, "U1", "C3", "3.0"),
        "no Dot works in the bot's thread"
    );
    // The owner: the Dot's own, else the user token's.
    assert!(ok(&s, "UOWN", "C1", "1.0") && !ok(&s, "UOTHEROWNER", "C1", "1.0"));
    assert!(ok(&s, "UOTHEROWNER", "C2", "2.0") && !ok(&s, "UOWN", "C2", "2.0"));
    // The token was removed: only a Dot with an owner of its own still has one.
    s.owner_user_id.clear();
    assert!(!ok(&s, "UOWN", "C1", "1.0") && !ok(&s, "", "C1", "1.0"));
    assert!(ok(&s, "UOTHEROWNER", "C2", "2.0"));
}

#[test]
fn a_replaced_dot_loses_its_threads_and_what_was_learned() {
    let mut s = state();
    s.learn_dot("d1", "U1", "coder", "B1");
    s.route(msg("U1", "C1", "1.1", "1.0"));
    s.replace_dot("d1", "U1");
    assert_eq!(s.watches.len(), 3, "the same user is no change");
    s.dots[0].instructions = "Be brief".into();
    s.replace_dot("d1", "U9");
    let d = &s.dots[0];
    assert_eq!((d.user_id.as_str(), d.bot_id.as_str()), ("U9", ""));
    assert_eq!(
        (d.channel.as_str(), d.instructions.as_str()),
        ("C1", "Be brief")
    );
    assert_eq!(s.watches.len(), 2);
    assert!(s.pending.is_empty(), "nothing of the old one is delivered");
    // A late `users.info` about the old one changes nothing.
    s.learn_dot("d1", "U1", "coder", "B1");
    assert_eq!(s.dots[0].bot_id, "");
}

#[test]
fn removing_a_dot_moves_the_default() {
    let mut s = state();
    s.remove_dot("d1");
    assert_eq!(s.default_dot().unwrap().name, "Writer");
    assert_eq!(s.watches.len(), 2);
    s.remove_dot("d2");
    assert!(s.default_dot().is_none());
}

#[test]
fn threads_are_removed_one_by_one_by_dot_or_when_answered() {
    let mut s = state();
    assert_eq!(s.forget_thread("C1", "9.0"), 0);
    assert_eq!(s.forget_thread("C3", "3.0"), 1);
    s.asked("C1", "1.0", "1.0", 100, false);
    s.asked("C2", "2.0", "2.0", 100, false);
    assert_eq!(s.forget_answered(), 0, "both still wait");
    s.dot_answered("C2", "2.0", 130);
    assert_eq!(s.forget_answered(), 1);
    assert_eq!(s.forget_dot_threads("d1"), 1);
    assert!(s.watches.is_empty());
}

#[test]
fn a_silent_dot_is_told_once_and_forgiven_when_it_answers() {
    let mut s = state();
    s.asked("C1", "1.0", "1.0", 1_000, false);
    assert!(s.overdue(1_000 + ANSWER_SECS - 1).is_empty());
    assert_eq!(s.overdue(1_000 + ANSWER_SECS).len(), 1);
    // Slack did not answer: looked at later.
    s.recheck("C1", "1.0", 5_000);
    assert!(s.overdue(4_999).is_empty());
    s.went_silent("C1", "1.0", 5_000);
    s.went_silent("C1", "1.0", 5_000);
    assert!(s.dot_is_silent("d1") && !s.dot_is_silent("d2"));
    let notices = s.notices_for(&Owner::Mono("m1".into()));
    assert_eq!(notices.len(), 1);
    assert!(notices[0].text().contains("Coder does not answer"));
    assert!(notices[0].text().contains("Do not send the task again"));
    assert_eq!(s.pending_owners(), [Owner::Mono("m1".into())]);
    assert!(s.overdue(i64::MAX).is_empty());
    // A late reply clears it, and the notice that was not delivered yet.
    s.route(msg("U1", "C1", "1.5", "1.0")).unwrap();
    assert!(!s.dot_is_silent("d1"));
    assert!(s.notices.is_empty());
    // By the bot only a recurring task may answer. The notice then blames no daily limit.
    s.asked("C2", "2.0", "2.0", 0, true);
    assert!(s.overdue(SLOW_WAIT_SECS - 1).is_empty());
    s.went_silent("C2", "2.0", SLOW_WAIT_SECS);
    let text = s.notices.last().unwrap().text();
    assert!(
        text.contains("ignores those") && !text.contains("daily limit"),
        "{text}"
    );
}

#[test]
fn someone_elses_message_is_no_answer() {
    let mut s = state();
    s.asked("C1", "1.0", "1.0", 0, false);
    s.route(msg("UOWN", "C1", "1.2", "1.0")).unwrap();
    s.route(msg("UPAL", "C1", "1.3", "1.0"));
    assert_eq!(s.overdue(ANSWER_SECS).len(), 1);
}

/// What an app from before several Dots saved.
fn old_file() -> Value {
    json!({
        "enabled": true,
        "watches": [
            {"channel": "C1", "threadTs": "1.0", "owner": {"mono": "m1"}, "createdAt": 5},
            {"channel": "C9", "threadTs": "2.0", "owner": {"session": 3}, "createdAt": 5}
        ],
        "seen": ["C1:1.0"],
        "pending": [],
        "dot": {"userId": "U1", "channel": "C1", "browserProfile": "", "instructions": "Be brief"},
        "ownerUserId": "UOWN",
        "dotBotId": "B1",
        "dotBotUser": "U1"
    })
}

#[test]
fn the_one_dot_of_an_older_app_is_taken_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(dir.path());
    std::fs::write(&path, old_file().to_string()).unwrap();
    let s = load(&path);
    let d = s.default_dot().unwrap().clone();
    assert_eq!((d.name.as_str(), d.user_id.as_str()), ("Dot", "U1"));
    assert_eq!((d.channel.as_str(), d.bot_id.as_str()), ("C1", "B1"));
    assert_eq!(
        (d.instructions.as_str(), d.browser_profile.as_str()),
        ("Be brief", "")
    );
    assert!(d.enabled && d.owner_user_id.is_empty());
    assert_eq!(s.owner_user_id, "UOWN");
    assert_eq!(s.watches[0].dot.as_ref(), Some(&d.id));
    assert_eq!(s.watches[1].dot, None);
    // The id is the same on the next start: a Mono may have saved it.
    assert_eq!(load(&path), s);
}

#[test]
fn an_older_app_still_finds_its_dot_and_no_dot_stays_none() {
    let dir = tempfile::tempdir().unwrap();
    let shared = Shared::open(path_in(dir.path()));
    shared.update(|s| *s = state()).unwrap();
    let read = || -> Value {
        serde_json::from_slice(&std::fs::read(path_in(dir.path())).unwrap()).unwrap()
    };
    assert_eq!(read()["dot"]["userId"], "U1");
    shared.update(|s| s.default_dot = "d2".into()).unwrap();
    assert_eq!(read()["dot"]["userId"], "U2");
    // With the last one removed, nothing comes back on the next start.
    shared
        .update(|s| {
            s.remove_dot("d1");
            s.remove_dot("d2");
        })
        .unwrap();
    assert!(load(&path_in(dir.path())).dots.is_empty());
}

#[test]
fn a_route_this_version_does_not_know_is_automatic() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(dir.path());
    save(&path, &state()).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("\"automatic\"", "\"pigeon\"")).unwrap();
    assert_eq!(load(&path).dots[0].route, RouteChoice::Automatic);
}

#[test]
fn a_reply_turn_says_the_dot_can_be_answered_in_the_thread() {
    let text = turn_text(&[msg("U1", "C1", "1.1", "1.0")]);
    assert!(text.contains(r#""threadTs":"1.0""#));
}

#[test]
fn a_dot_is_not_sent_into_a_thread_that_is_not_its_own() {
    let s = state();
    for thread in ["9.0", "3.0"] {
        let ask = Ask {
            named: Some("Coder"),
            thread_ts: Some(thread),
            ..Ask::default()
        };
        let err = chosen(&s, ask).unwrap_err();
        assert!(err.contains("not one of the Dot Coder"), "{err}");
    }
}

#[test]
fn a_silence_ends_with_an_answer_elsewhere_or_after_a_day() {
    let mut s = state();
    s.asked("C1", "1.0", "1.0", 0, false);
    let old = s.watch_in(Some("C1"), "1.0").unwrap().clone();
    s.went_silent("C1", "1.0", 1_000);
    s.dot_works("d2");
    assert!(s.dot_is_silent("d1"));
    assert!(!s.has_old_silence(1_000 + SILENT_SECS - 1));
    let mut later = s.clone();
    later.forget_old_silence(1_000 + SILENT_SECS);
    assert!(!later.dot_is_silent("d1"));
    s.dot_works("d1");
    assert!(!s.dot_is_silent("d1"));
    // A newer question in the thread is not the one that was looked at.
    assert!(s.still_asked(&old));
    s.asked("C1", "1.0", "1.9", 2_000, false);
    assert!(!s.still_asked(&old));
}

#[test]
fn a_reply_in_an_expired_thread_of_a_dot_is_refused_not_posted_by_the_bot() {
    let s = state();
    let at = |channel, thread| Ask {
        channel: Some(channel),
        thread_ts: Some(thread),
        ..Ask::default()
    };
    let err = chosen(&s, at("C1", "0.5")).unwrap_err();
    assert!(err.contains("not watched any more"), "{err}");
    assert_eq!(chosen(&s, at("C3", "0.5")), Ok(None), "no Dot works there");
    let person = Ask {
        mention: Some("UPAL"),
        ..at("C1", "0.5")
    };
    assert_eq!(chosen(&s, person), Ok(None));
}
