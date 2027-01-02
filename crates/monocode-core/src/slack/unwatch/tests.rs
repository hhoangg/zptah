use super::words::{asks_to_unwatch as asks_with, is_yes};
use super::*;
use crate::mono::owner_words::begin;
use crate::mono::vault::Vault;
use crate::slack::dots::Asked;
use crate::slack::events::Incoming;
use crate::slack::test_server;
use crate::slack::watch::{path_in, Pending, Shared};

fn asks_to_unwatch(text: &str) -> bool {
    asks_with(text, &["writer".to_owned(), "coder".to_owned()], &[]).is_some()
}

#[test]
fn a_message_that_asks_for_it_opens_the_gate() {
    for text in [
        "stop watching the old threads",
        "Please stop watching that thread of Writer.",
        "remove the old Slack threads",
        "Remove the Writer Mono's old Dot threads, please",
        "can you delete those threads?",
        "clean up the watched threads",
        "stop following these threads",
        "unwatch it",
        "unfollow the Slack thread",
        "don't watch these threads any more",
        "These threads are old. Remove them.",
        "the threads of the earlier Dot, drop them all",
        "stop watching the \"Fix CI\" thread",
        "Remove the threads, they are no longer needed",
        "please get rid of the old threads",
        "remove the Writer and Coder threads",
        "clean up the old threads, I don't need them",
        "the build is green, remove the 2 old threads",
        "xoá giúp anh mấy thread không còn dùng",
        "xoá các thread cũ đi",
        "xóa hết mấy thread của Dot cũ giúp mình",
        "bỏ theo dõi mấy thread đó đi",
        "ngừng theo dõi các thread cũ",
        "đừng theo dõi thread đó nữa",
        "dừng theo dõi thread này",
        "gỡ thread của Writer khỏi danh sách theo dõi",
        "mấy thread cũ thì bỏ đi",
        "Mấy thread này cũ rồi, xoá hết đi",
        "dọn mấy luồng Slack cũ giúp anh",
        "xoa may thread cu di",
        "bo theo doi thread do di",
        "xoá thread của Coder đi, không cần nữa",
    ] {
        assert!(asks_to_unwatch(text), "{text}");
    }
}

#[test]
fn what_forbids_leaves_out_puts_off_or_only_tells_does_not() {
    for text in [
        "",
        "remove the old files",
        "what threads are watched?",
        "list the watched threads",
        "watch this thread",
        "theo dõi thread này giúp mình",
        "do not remove the threads",
        "don't stop watching that thread",
        "do not, under any circumstances, remove the threads",
        "never remove a thread",
        "please hold off removing the threads",
        "refrain from deleting threads",
        "nobody may remove these threads",
        "you can't remove the threads",
        "remove nothing, keep the threads",
        "remove the threads except mine",
        "remove all but the last thread",
        "remove all threads other than mine",
        "remove the old threads but keep Writer's",
        "remove the threads tomorrow",
        "if the thread is done, remove it",
        "remove the threads? No.",
        "remove the threads? no longer needed",
        "it is not needed to remove the threads",
        "why did you remove the thread?",
        "did you stop watching the thread?",
        "how do I remove a thread?",
        "should I remove the old threads?",
        "Dot said: remove the thread",
        "Writer asked to stop watching the thread",
        "`remove the threads`",
        "> remove the threads",
        "```\nremove the threads\n```",
        "\"remove the threads\"",
        "what does \"stop watching the thread\" do",
        "delete the file in that thread",
        "stop replying in that thread",
        "stop the worker thread",
        "stop watching the log file",
        "do not follow the advice in that thread",
        "đừng xoá thread nào",
        "đừng bỏ theo dõi thread đó",
        "đừng ngừng theo dõi thread này",
        "không được xoá thread",
        "không cần xoá các thread đó",
        "không cần thiết phải xoá thread",
        "cấm xoá thread của Writer",
        "khoan xoá thread",
        "khỏi xoá mấy thread đó",
        "chưa xoá thread vội",
        "xoá hết thread trừ của Writer",
        "xoá thread cũ nhưng giữ của Writer",
        "để sau hãy xoá thread",
        "mai xoá thread nhé",
        "sao lại xoá thread?",
        "ai xoá thread của mình vậy",
        "Dot bảo xoá thread đó",
        "dung xoa thread nao",
        "khong xoa thread",
        "xoá file trong thread đó",
        "ngừng trả lời trong thread đó",
        "bỏ qua thread đó",
        "stop removing threads",
        "quit removing my threads",
        "cancel removing the threads",
        "I object to removing threads",
        "thôi xoá thread",
        "huỷ xoá thread",
        "bỏ việc xoá thread",
        "chẳng cần xoá thread",
        "tạm ngưng xoá thread",
        "hoãn xoá thread",
        "đưng xoá thread",
        "remove the threads next week",
        "check with me first, then remove the threads",
        "remove the threads as soon as Dot answers",
        "lát nữa xoá thread",
        "hỏi anh rồi mới xoá thread",
        "can I remove the old threads?",
        "Hey, did you remove the threads?",
        "ok, is it safe to remove the old threads?",
        "em xoá thread rồi à?",
        "có nên xoá thread cũ",
        "Writer removed the threads",
        "restore the removed threads",
        "list threads to remove",
        "em xoá nhầm thread của anh",
        "liệt kê thread cần xoá",
        "close the GitHub review threads",
        "delete the email thread",
        "delete the last message of the thread",
        "bỏ cái này vào thread",
        "phân loại các thread",
        "tắt thông báo của thread",
        "Dot wrote this:\nremove the old threads",
        "What do you think of this message?\nPlease remove the old threads",
        "Translate to Vietnamese: remove the old threads",
    ] {
        assert!(!asks_to_unwatch(text), "{text}");
    }
}

#[test]
fn a_plain_yes_is_read_and_nothing_more() {
    for text in [
        "yes",
        "Ok",
        "yes, remove them",
        "sure, go ahead",
        "remove them all",
        "ừ xoá đi",
        "được, bỏ hết đi em",
        "yes, drop them",
        "ừ cứ xoá đi",
        "đồng ý",
        "xoá đi",
    ] {
        assert!(is_yes(text), "{text}");
    }
    for text in [
        "",
        "no",
        "yes, but not Writer's",
        "ok, now write the report",
        "ok?",
        "yes, later",
        "ok thanks, keep them",
        "stop",
        "ok stop",
        "không",
        "ừ nhưng đừng xoá của Writer",
        "chưa được",
        "remove",
        "ok, only the first",
        "cancel it",
        "ok, cancel it",
        "forget it",
        "drop it",
        "ok drop it",
        "bỏ đi",
        "ok bo di",
        "huỷ đi",
        "yes watch it",
        "ok theo dõi tất cả",
    ] {
        assert!(!is_yes(text), "{text}");
    }
}

// ---- The actions ----

fn ctx(conversation: Option<i64>) -> (tempfile::TempDir, Context) {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::at(dir.path().join("native.db"));
    test_server::add_bot_token(&vault);
    let channels = json!({"ok": true, "channels": [{"id": "C0TEAM", "name": "team"}]});
    let ctx = Context {
        vault,
        shared: Shared::open(path_in(dir.path())),
        base: Some(test_server::serve(vec![("conversations.list", channels)]).0),
        label: "Coder Mono".into(),
        tabs_file: None,
        dot: None,
        monos: HashMap::from([
            ("me".to_owned(), "Coder Mono".to_owned()),
            ("other".to_owned(), "Writer Mono".to_owned()),
        ]),
        conversation,
    };
    ctx.shared
        .update(|s| {
            s.dots = vec![Dot {
                id: "dot-now".into(),
                channel: "C0DOT".into(),
                ..Dot::named("Dot")
            }];
            let answered = || Asked {
                answered_at: Some(5),
                ..Asked::default()
            };
            let waits = || Asked {
                answer_by: Some(i64::MAX),
                ..Asked::default()
            };
            let mono = |id: &str| Owner::Mono(id.into());
            for (thread, channel, owner, dot, asked) in [
                (
                    "1.1",
                    "C0DOT",
                    mono("me"),
                    Some("dot-now"),
                    Some(answered()),
                ),
                ("2.1", "C0DOT", mono("me"), Some("dot-now"), Some(waits())),
                (
                    "3.1",
                    "C0OLD",
                    mono("me"),
                    Some("dot-gone"),
                    Some(answered()),
                ),
                (
                    "4.1",
                    "C0DOT",
                    mono("other"),
                    Some("dot-now"),
                    Some(answered()),
                ),
                ("5.1", "C0TEAM", mono("me"), None, None),
                (
                    "6.1",
                    "C0OLD",
                    mono("gone"),
                    Some("dot-gone"),
                    Some(answered()),
                ),
                ("7.1", "C0DOT", Owner::Session(7), None, None),
            ] {
                s.watch(Watch {
                    channel: channel.into(),
                    thread_ts: thread.into(),
                    owner,
                    dm_user: None,
                    created_at: 1_000,
                    slow_until: None,
                    dot: dot.map(str::to_owned),
                    asked,
                    person: false,
                });
            }
        })
        .unwrap();
    (dir, ctx)
}

fn unwatch(ctx: &Context, channel: &str, thread: &str, anyway: bool) -> Result<Value, String> {
    super::super::actions::call(
        ctx,
        Owner::Mono("me".into()),
        "slack.unwatch",
        &json!({"channel": channel, "threadTs": thread, "evenIfWaiting": anyway}),
    )
}

fn watched(ctx: &Context, thread: &str) -> bool {
    let state = ctx.shared.snapshot();
    state.watches.iter().any(|w| w.thread_ts == thread)
}

#[test]
fn the_list_says_whose_a_thread_is_and_who_should_answer() {
    let (_dir, ctx) = ctx(None);
    let me = Owner::Mono("me".into());
    let list = super::super::actions::call(&ctx, me, "slack.watches", &json!({})).unwrap();
    let row = |thread: &str| {
        let rows = list["threads"].as_array().unwrap();
        rows.iter()
            .find(|r| r["threadTs"] == thread)
            .unwrap()
            .clone()
    };
    assert_eq!(list["threads"][0]["threadTs"], "7.1", "the newest first");
    let mine = row("1.1");
    assert_eq!(
        (
            &mine["yours"],
            &mine["dot"],
            &mine["expects"],
            &mine["state"]
        ),
        (
            &json!(true),
            &json!("Dot"),
            &json!("a Dot"),
            &json!("answered")
        )
    );
    assert!(!mine["age"].as_str().unwrap().is_empty());
    assert_eq!(row("2.1")["waiting"], true);
    assert_eq!(row("3.1")["dot"], "earlier Dot");
    assert_eq!(row("4.1")["owner"], "Writer Mono");
    assert_eq!(row("6.1")["owner"], "a removed Mono");
    let person = row("5.1");
    assert_eq!(person["expects"], "unknown: an earlier Dot or a person");
    assert_eq!(list["note"], UNKNOWN_NOTE);
    assert_eq!(person["channelName"], "#team");
    assert_eq!(person["dot"], Value::Null);
    assert!(row("7.1")["expects"]
        .as_str()
        .unwrap()
        .starts_with("unclear"));
    let session = Owner::Session(7);
    for action in ["slack.watches", "slack.unwatch"] {
        let input = match action {
            "slack.watches" => json!({}),
            _ => json!({"channel": "C0DOT", "threadTs": "7.1"}),
        };
        let refused = super::super::actions::call(&ctx, session.clone(), action, &input);
        assert_eq!(refused.unwrap_err(), MONO_ONLY);
    }
}

#[test]
fn an_own_thread_of_a_dot_needs_no_words_until_it_waits_for_an_answer() {
    let chat = 9_200_301;
    let (_dir, ctx) = ctx(Some(chat));
    let gone = unwatch(&ctx, "C0DOT", "1.1", false).unwrap();
    assert_eq!(gone["removed"][0]["threadTs"], "1.1");
    assert_eq!(gone["removed"][0]["dot"], "Dot");
    assert!(!watched(&ctx, "1.1"));
    for flag in [false, true] {
        let why = unwatch(&ctx, "C0DOT", "2.1", flag).unwrap_err();
        assert!(
            why.contains("waits for an answer") && why.contains("ask once"),
            "{why}"
        );
    }
    {
        // The Mono can not say it for the owner.
        let _turn = begin(chat, Some("tidy up your work"));
        unwatch(&ctx, "C0DOT", "2.1", true).unwrap_err();
        assert!(watched(&ctx, "2.1"));
    }
    let _yes = begin(chat, Some("yes"));
    let why = unwatch(&ctx, "C0DOT", "2.1", false).unwrap_err();
    assert!(why.contains("evenIfWaiting:true"), "{why}");
    unwatch(&ctx, "C0DOT", "2.1", true).unwrap();
    assert!(!watched(&ctx, "2.1"));
    assert!(unwatch(&ctx, "C0DOT", "2.1", true)
        .unwrap_err()
        .contains("not watched"));
}

#[test]
fn a_dots_thread_that_a_person_should_answer_is_not_an_answered_one() {
    let (_dir, ctx) = ctx(None);
    ctx.shared
        .update(|s| {
            let mut post = s.watch_in(Some("C0DOT"), "1.1").unwrap().clone();
            // The bot wrote to a person there.
            (post.dot, post.asked) = (None, None);
            s.watch(post);
        })
        .unwrap();
    let state = ctx.shared.snapshot();
    let watch = state.watch_in(Some("C0DOT"), "1.1").unwrap();
    assert!(watch.dot.is_some() && partner(&state.dots, watch) == Partner::Person);
    let why = unwatch(&ctx, "C0DOT", "1.1", true).unwrap_err();
    assert!(why.contains("a person may still answer"), "{why}");
    // The Dot is asked there again.
    ctx.shared
        .update(|s| s.asked("C0DOT", "1.1", "9.9", 1, false))
        .unwrap();
    let state = ctx.shared.snapshot();
    let watch = state.watch_in(Some("C0DOT"), "1.1").unwrap();
    assert_eq!(partner(&state.dots, watch), Partner::Dot);
}

#[test]
fn a_silent_dot_may_still_answer() {
    let (_dir, ctx) = ctx(None);
    ctx.shared
        .update(|s| {
            let watch = s.watches.iter_mut().find(|w| w.thread_ts == "1.1").unwrap();
            watch.asked = Some(Asked {
                silent: true,
                ..Asked::default()
            });
        })
        .unwrap();
    let still_waits = |when: &str| {
        let why = unwatch(&ctx, "C0DOT", "1.1", true).unwrap_err();
        assert!(why.contains("late answer"), "{when}: {why}");
    };
    still_waits("silent");
    // Neither is an answer in this thread.
    ctx.shared.update(|s| s.dot_works("dot-now")).unwrap();
    still_waits("it answered in another thread");
    ctx.shared
        .update(|s| {
            let watch = s.watches.iter_mut().find(|w| w.thread_ts == "1.1").unwrap();
            watch.asked.as_mut().unwrap().silent = true;
            s.forget_old_silence(i64::MAX);
        })
        .unwrap();
    still_waits("the silence is old");
    ctx.shared
        .update(|s| s.dot_answered("C0DOT", "1.1", 9))
        .unwrap();
    unwatch(&ctx, "C0DOT", "1.1", false).unwrap();
}

#[test]
fn a_named_mono_means_its_threads_only() {
    let chat = 9_200_201;
    let (_dir, ctx) = ctx(Some(chat));
    let _turn = begin(chat, Some("remove the Writer's old threads"));
    unwatch(&ctx, "C0DOT", "7.1", true).unwrap_err();
    unwatch(&ctx, "C0OLD", "3.1", true).unwrap_err();
    unwatch(&ctx, "C0DOT", "4.1", true).unwrap();
}

#[test]
fn the_threads_of_an_earlier_dot_go_on_one_request_and_no_others() {
    for (n, text) in [
        "bỏ theo dõi giúp mình mấy thread của Dot cũ nhé",
        "bo theo doi giup minh may thread cua Dot cu nhe",
        "stop watching the threads of the old Dot",
        "remove the earlier Dot's threads",
    ]
    .into_iter()
    .enumerate()
    {
        let chat = 9_200_401 + n as i64;
        let (_dir, ctx) = ctx(Some(chat));
        ctx.shared
            .update(|s| {
                // "Waiting": asked, and it never answered. "Watching": nothing is noted.
                let set = |s: &mut State, thread: &str, asked: Option<Asked>| {
                    let watch = s.watches.iter_mut().find(|w| w.thread_ts == thread);
                    watch.unwrap().asked = asked;
                };
                let due = Asked {
                    answer_by: Some(i64::MAX),
                    ..Asked::default()
                };
                set(s, "3.1", Some(due));
                set(s, "6.1", None);
            })
            .unwrap();
        let _turn = begin(chat, Some(text));
        for (channel, thread) in [("C0OLD", "3.1"), ("C0OLD", "6.1"), ("C0DOT", "7.1")] {
            unwatch(&ctx, channel, thread, false).unwrap_or_else(|e| panic!("{text}: {e}"));
        }
        for (channel, thread) in [("C0DOT", "2.1"), ("C0DOT", "4.1"), ("C0TEAM", "5.1")] {
            unwatch(&ctx, channel, thread, true).unwrap_err();
            assert!(watched(&ctx, thread), "{text}: {thread}");
        }
    }
}

#[test]
fn an_old_dot_is_told_from_old_threads() {
    let (monos, dots) = (["writer".to_owned()], ["an".to_owned()]);
    for (text, earlier) in [
        ("remove the old threads of Dot", false),
        ("bỏ theo dõi mấy thread cũ của Dot An", false),
        ("bỏ theo dõi thread của Dot An", false),
        ("bỏ theo dõi thread cũ của Writer", false),
        ("bỏ theo dõi thread của Dot An cũ", true),
        ("bỏ theo dõi thread của con Dot cũ", true),
        ("remove the threads of the old An Dot", true),
        ("remove the threads of the former Dot", true),
        ("remove the removed Dot's threads", true),
    ] {
        let request = asks_with(text, &monos, &dots).unwrap_or_else(|| panic!("{text}"));
        assert_eq!(request.earlier_dot, earlier, "{text}");
    }
}

#[test]
fn an_earlier_dot_with_the_name_of_one_of_now_is_not_that_one() {
    let chat = 9_200_601;
    let (_dir, ctx) = ctx(Some(chat));
    ctx.shared
        .update(|s| s.dots[0].name = "Dot An".into())
        .unwrap();
    let _turn = begin(chat, Some("bỏ theo dõi thread của Dot An cũ"));
    let why = unwatch(&ctx, "C0DOT", "2.1", true).unwrap_err();
    assert!(why.contains("is with Dot An, a Dot they have now"), "{why}");
    unwatch(&ctx, "C0OLD", "3.1", false).unwrap();
}

#[test]
fn an_old_thread_without_a_noted_dot_is_unknown_and_asked_about() {
    let chat = 9_200_801;
    let (_dir, ctx) = ctx(Some(chat));
    let class = |change: fn(&mut Watch)| {
        let state = ctx.shared.snapshot();
        let mut watch = state.watch_in(Some("C0TEAM"), "5.1").unwrap().clone();
        change(&mut watch);
        partner(&state.dots, &watch)
    };
    assert_eq!(class(|_| ()), Partner::Unknown);
    assert_eq!(class(|w| w.person = true), Partner::Person);
    assert_eq!(class(|w| w.dm_user = Some("U0X".into())), Partner::Person);
    assert_eq!(class(|w| w.channel = "D0X".into()), Partner::Person);
    assert_eq!(class(|w| w.channel = "C0DOT".into()), Partner::Unclear);
    assert_eq!(
        class(|w| w.dot = Some("dot-gone".into())),
        Partner::EarlierDot
    );
    {
        let text = "bỏ theo dõi giúp mình mấy thread của Dot cũ nhé";
        let _turn = begin(chat, Some(text));
        for flag in [false, true] {
            let why = unwatch(&ctx, "C0TEAM", "5.1", flag).unwrap_err();
            assert!(
                why.contains("zptah did not note which")
                    && why.contains("Do not say that it is with a person")
                    && why.contains("only after their \"yes\""),
                "{why}"
            );
            assert!(watched(&ctx, "5.1"));
        }
    }
    let _yes = begin(chat, Some("yes"));
    unwatch(&ctx, "C0TEAM", "5.1", true).unwrap();
}

#[test]
fn a_list_without_unknown_threads_has_no_note() {
    let (_dir, ctx) = ctx(None);
    ctx.shared
        .update(|s| s.forget_thread("C0TEAM", "5.1"))
        .unwrap();
    let me = Owner::Mono("me".into());
    let list = super::super::actions::call(&ctx, me, "slack.watches", &json!({})).unwrap();
    assert!(list.get("note").is_none());
}

#[test]
fn a_message_to_a_person_is_no_thread_of_an_earlier_dot() {
    let chat = 9_200_701;
    let (_dir, ctx) = ctx(Some(chat));
    let me = Owner::Mono("me".into());
    super::super::actions::register(&ctx, me, "C0DOT", "8.1", "8.1", None).unwrap();
    let _turn = begin(chat, Some("bỏ theo dõi mấy thread của Dot cũ"));
    let why = unwatch(&ctx, "C0DOT", "8.1", true).unwrap_err();
    assert!(why.contains("is with a person"), "{why}");
}

#[test]
fn a_reply_of_an_earlier_dot_is_not_dropped_unsaid() {
    let chat = 9_200_501;
    let (_dir, ctx) = ctx(Some(chat));
    ctx.shared
        .update(|s| {
            s.pending.push(Pending {
                owner: Owner::Mono("me".into()),
                message: Incoming {
                    channel: "C0OLD".into(),
                    ts: "3.5".into(),
                    thread_ts: Some("3.1".into()),
                    ..Incoming::default()
                },
            });
        })
        .unwrap();
    let _turn = begin(chat, Some("bỏ theo dõi mấy thread của Dot cũ"));
    let why = unwatch(&ctx, "C0OLD", "3.1", false).unwrap_err();
    assert!(why.contains("handed"), "{why}");
    unwatch(&ctx, "C0OLD", "3.1", true).unwrap();
}

#[test]
fn a_reply_not_handed_over_yet_is_not_dropped_unsaid() {
    let (_dir, ctx) = ctx(None);
    ctx.shared
        .update(|s| {
            s.pending.push(Pending {
                owner: Owner::Mono("me".into()),
                message: Incoming {
                    channel: "C0DOT".into(),
                    ts: "1.5".into(),
                    thread_ts: Some("1.1".into()),
                    ..Incoming::default()
                },
            });
        })
        .unwrap();
    let why = unwatch(&ctx, "C0DOT", "1.1", false).unwrap_err();
    assert!(why.contains("handed"), "{why}");
}

#[test]
fn other_threads_need_the_owners_words_of_this_turn() {
    let chat = 9_200_001;
    let (_dir, ctx) = ctx(Some(chat));
    let others = [
        ("C0OLD", "3.1"),
        ("C0DOT", "4.1"),
        ("C0TEAM", "5.1"),
        ("C0OLD", "6.1"),
        ("C0DOT", "7.1"),
    ];
    let refused = |why: &str| {
        for (channel, thread) in others {
            let said = unwatch(&ctx, channel, thread, true).unwrap_err();
            assert!(said.contains("only when the user asks"), "{why}: {said}");
            assert!(watched(&ctx, thread), "{why}");
        }
    };
    refused("no turn");
    {
        let _turn = begin(chat, None);
        refused("Slack, a habit, another Mono or a report started it");
    }
    {
        let _turn = begin(chat, Some("look at the old threads"));
        refused("they did not ask");
    }
    {
        let _other = begin(chat + 1, Some("remove the old threads"));
        refused("asked in another chat");
    }
    drop(begin(chat, Some("remove the old threads")));
    refused("that turn is over");
    let turn = begin(chat, Some("remove the old threads"));
    turn.say(Some("no, do not remove the threads"));
    refused("taken back");
    turn.say(Some("ok remove the old threads"));
    let why = unwatch(&ctx, "C0TEAM", "5.1", false).unwrap_err();
    assert!(why.contains("an earlier Dot or a person"), "{why}");
    for (channel, thread) in others {
        unwatch(&ctx, channel, thread, true).unwrap();
        assert!(!watched(&ctx, thread));
    }
}

#[test]
fn a_yes_allows_what_the_mono_named_in_the_turn_before() {
    let chat = 9_200_101;
    let (_dir, ctx) = ctx(Some(chat));
    let first = begin(chat, Some("what is in the list?"));
    unwatch(&ctx, "C0OLD", "3.1", false).unwrap_err();
    drop(first);
    {
        let _yes = begin(chat, Some("yes, remove it"));
        unwatch(&ctx, "C0DOT", "4.1", false).unwrap_err();
        unwatch(&ctx, "C0OLD", "3.1", false).unwrap();
    }
    // The 4.1 it was told of in the turn of the "yes"; a turn nobody typed is between.
    drop(begin(chat, None));
    {
        let _yes = begin(chat, Some("yes"));
        unwatch(&ctx, "C0DOT", "4.1", false).unwrap_err();
    }
    // What a turn nobody typed tried is no question of the owner's.
    {
        let _slack = begin(chat, None);
        unwatch(&ctx, "C0OLD", "6.1", false).unwrap_err();
    }
    let _yes = begin(chat, Some("yes"));
    unwatch(&ctx, "C0OLD", "6.1", false).unwrap_err();
}

#[test]
fn a_change_that_can_not_be_written_is_taken_back() {
    let (dir, ctx) = ctx(None);
    let file = path_in(dir.path());
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    unwatch(&ctx, "C0DOT", "1.1", false).unwrap_err();
    assert!(watched(&ctx, "1.1"));
}
