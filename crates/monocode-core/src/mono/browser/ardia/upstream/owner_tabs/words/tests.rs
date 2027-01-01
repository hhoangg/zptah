use super::*;

fn ask(text: &str) -> Ask {
    ask_of(text, Ask::default())
}
/// Whether the user's own tab on `url` may be closed after `text`.
fn may_close(text: &str, url: &str, title: &str) -> bool {
    let ask = ask(text);
    ask.close
        && !keeps_tab(&ask.kept, url, title, "")
        && (ask.own || names_tab(&ask.named, url, title))
}
const YOUTUBE: (&str, &str) = ("https://www.youtube.com/watch?v=1", "A song - YouTube");
const GITHUB: (&str, &str) = (
    "https://github.com/o/r/pull/7",
    "Fix it by kim · Pull Request #7",
);
const BANK: (&str, &str) = ("https://bank.example/account", "My account");

#[test]
fn a_request_for_the_users_own_tabs_is_understood_in_vietnamese() {
    for text in [
        "đóng tab của mình",
        "đóng tab của mình đi",
        "đóng giúp mình mấy tab của mình nhé",
        "giúp mình đóng hết tab của mình với",
        "Mono ơi, đóng tab của anh giúp anh nhé",
        "3) Sau đó đóng tab của mình.",
        "1. Đọc issue\n2. Tóm tắt lại\n3. Đóng các tab của mình",
        "Mình xem xong rồi. Đóng hết mấy tab mình mở nhé.",
        "dong tab cua minh",
        "dong het tab cua minh di",
        "dong giup minh may tab cua minh nhe",
        "giup minh dong tab minh mo",
        "đóng luôn mấy tab mình đang mở",
        "đóng mấy tab mà mình đã mở hôm qua",
        "tắt hết tab của tôi",
        "tat giup toi cac tab cua toi",
        "dọn tab của chị nhé",
        "đóng tab của em đi ạ",
        "máy chậm quá, đóng bớt tab của mình đi",
        "tab của mình nhiều quá, đóng hết đi",
        "em đóng tab của anh được không?",
        "đóng tab của các mono và tab của mình",
        "Xong việc thì đóng tab của mình, rồi báo lại nhé",
        "mình không dùng nữa nên đóng hết tab của mình đi",
        "đừng lo, đóng tab của mình đi",
        "đóng tab mình nhé",
        "xoá hết các tab của mình",
    ] {
        let got = ask(text);
        assert!(got.close && got.own, "{text}: {got:?}");
    }
}

#[test]
fn a_request_for_the_users_own_tabs_is_understood_in_english() {
    for text in [
        "close my tabs",
        "please close my tabs",
        "can you close all my open tabs?",
        "3) Then close my tabs and tell me what is left.",
        "- read the page\n- close my tabs",
        "close the tabs I opened",
        "Close the Monos' tabs and the tabs I've opened",
        "I'm done here. Close my browser tabs, thanks!",
        "my tabs are old, close them",
        "would you mind closing my tabs?",
        "close my GitHub and YouTube tabs",
        "After that, shut my tabs",
        "Could you tidy up my tabs when you are done?",
        "get rid of my old tabs",
        "close your tabs and mine",
        "don't worry, just close my tabs",
        "close my tabs but open the report first",
    ] {
        let got = ask(text);
        assert!(got.close && got.own, "{text}: {got:?}");
    }
}

#[test]
fn closing_without_naming_the_owner_leaves_out_their_tabs() {
    for text in [
        "close all tabs",
        "please close your own tabs",
        "3) Then close the other Monos' tabs",
        "close my monos' tabs",
        "my browser is slow, close all tabs",
        "I opened a pull request, now close the Monos' tabs",
        "đóng hết tab đi",
        "đóng tab của các mono",
        "dong het tab cua cac mono giup minh",
        "đóng giúp mình tab của các mono nhé",
        "giúp mình mở trang khác rồi đóng tab của mono",
        "đóng tab của các mono của mình",
        "dọn tab giúp anh",
        "đóng tab không dùng nữa",
        "close the Monos' tabs, not my tabs",
        "close the tabs but keep the tabs I opened",
        "đóng tab của các mono, đừng đóng tab của mình",
        "đóng tab của các mono, không phải tab của mình",
        "đóng tab của các mono, đừng đụng tab của anh",
        "close all tabs other than mine",
        "close all tabs other than my tabs",
        "Close the Monos' tabs instead of mine",
        "close the Monos' tabs rather than my tabs",
        "đóng tab của các mono thay vì tab của mình",
        "close all tabs except mine",
        "đóng tab của các mono, tab của mình thì đừng đụng",
        "đóng tab của các mono, tab của mình thì giữ nguyên",
        "đóng hết tab đi, còn tab của mình thì để nguyên",
        "đóng hết tab đi còn tab của mình thì thôi",
        "dong het tab di, tab cua minh thi de nguyen",
        "đóng tab của mono, tab của mình mình tự đóng",
        "Close the Monos' tabs, my tabs stay open",
        "close the Monos' tabs and leave my tabs alone",
        "close the Monos' tabs while my tabs stay open",
        "I like my tabs. Close the Monos' tabs",
        "check my tabs, then close the Monos' tabs",
        "My tabs are important, close the other tabs",
        "Mình cần tab của mình, đóng mấy tab khác đi",
        "My tabs are important, close the others",
        "I need my tabs, so close only yours",
        "Mình cần tab của mình, đóng mấy cái khác đi",
        "Close the Monos' tabs because my tabs are slow",
        "close the Monos' tabs to make my tabs faster",
        "Close the Monos' tabs my tabs are slow",
        "đóng tab của các mono vì tab của mình chạy chậm quá",
        "đóng tab của các mono để tab của mình chạy nhanh hơn",
        "đóng tab của mono, tab youtube thì đừng đụng",
    ] {
        let got = ask(text);
        assert!(got.close && got.list && !got.own, "{text}: {got:?}");
        assert!(!may_close(text, BANK.0, BANK.1), "{text}");
    }
}

#[test]
fn a_named_site_or_title_means_that_tab_and_no_other() {
    for text in [
        "đóng tab youtube",
        "đóng giúp mình tab YouTube nhé",
        "dong tab youtube di",
        "đóng youtube với mấy tab bank.example",
        "close the YouTube tab",
        "close the tabs on youtube.com",
        "close the Jira, Linear and YouTube tabs",
        "close the \"YouTube\" tab",
    ] {
        assert!(may_close(text, YOUTUBE.0, YOUTUBE.1), "{text}");
        assert!(!may_close(text, GITHUB.0, GITHUB.1), "{text}");
    }
    assert!(may_close("close the tab \"My account\"", BANK.0, BANK.1));
    assert!(may_close("đóng tab docs", "https://docs.google.com/x", ""));
    // Only what stands at the tabs or the close names one.
    let text = "Read the YouTube page, then close the Monos' tabs";
    assert!(ask(text).close && !may_close(text, YOUTUBE.0, YOUTUBE.1));
    // A page can not name itself with the words of every request.
    for title in ["close tab tabs", "Monos other all my", "đóng tab của mono"] {
        assert!(
            !may_close("close the other Monos' tabs", BANK.0, title),
            "{title}"
        );
        assert!(
            !may_close("đóng tab của các mono đi", BANK.0, title),
            "{title}"
        );
    }
}

#[test]
fn what_is_left_out_stays() {
    for text in [
        "close my tabs except the GitHub one",
        "close all my tabs, but not GitHub",
        "close my tabs but keep github open",
        "close all but the github tab, my tabs too",
        "đóng hết tab của mình trừ tab github",
        "đóng hết tab của mình, trừ github, nhé",
        "dong het tab cua minh tru github",
        "trừ tab github ra, đóng hết tab của mình",
        "đóng tab của mình nhưng giữ lại github",
        "đóng tab của mình, đừng đóng tab github",
        "đừng đóng github, đóng tab của mình thôi",
    ] {
        assert!(
            !may_close(text, GITHUB.0, GITHUB.1),
            "{text}: {:?}",
            ask(text)
        );
    }
    for text in [
        "close my tabs except the GitHub one",
        "đóng hết tab của mình trừ tab github",
        "trừ tab github ra, đóng hết tab của mình",
        "đóng tab của mình, đừng đóng tab github",
    ] {
        assert!(
            may_close(text, YOUTUBE.0, YOUTUBE.1),
            "{text}: {:?}",
            ask(text)
        );
    }
    // "Not mine" wins over a site that was named.
    let text = "close the YouTube tabs but not my tabs";
    assert!(!may_close(text, YOUTUBE.0, YOUTUBE.1));
    // The name of a Mono keeps its tabs.
    let text = ask("đóng hết tab trừ tab của MonoDino");
    assert!(keeps_tab(&text.kept, "https://a.example/", "", "MonoDino"));
}

#[test]
fn a_message_that_forbids_or_does_not_ask_opens_nothing() {
    for text in [
        "do not close any tab",
        "don't close my tabs",
        "Don’t close my tabs",
        "dont close my tabs",
        "please never close my tabs",
        "please avoid closing my tabs",
        "you must not close any tabs",
        "ask me before closing my tabs",
        "ask me before you close my tabs",
        "work without closing my tabs",
        "stop closing my tabs",
        "there is no need to close my tabs",
        "don't go and close my tabs",
        "Close my tabs, but not now",
        "Close all tabs. Actually, do not close them.",
        "close my tabs. No, do not close my tabs.",
        "đừng đóng tab nào",
        "đừng đóng tab của mình",
        "đừng có đóng tab của mình nhé",
        "dung dong tab cua minh",
        "không được đóng tab của mình",
        "không nên đóng tab của mình",
        "khong dong tab nao het",
        "ko đóng tab nhé",
        "chưa cần đóng tab đâu",
        "khoan đóng tab đã",
        "cấm đóng tab của mình",
        "không được phép đóng tab của mình",
        "không được tự tiện đóng tab của mình",
        "không cần thiết phải đóng tab của mình",
        "mình không đồng ý đóng tab của mình",
        "There's no reason to close my tabs",
        "không cho đóng tab của mình",
        "không ai được đóng tab của mình",
        "mình không bảo em đóng tab của mình",
        "Đừng, đóng tab của mình là mất việc đấy",
        "Do not, under any circumstances, close my tabs",
        "Do not, please, close my tabs",
        "Hold off on closing my tabs",
        "refrain from closing my tabs",
        "nobody should close my tabs",
        "no one should close my tabs",
        "hỏi mình trước khi đóng tab",
        "đóng tab của mình để sau nhé",
        // Nothing about tabs, or nothing about closing.
        "press the Tab key",
        "read the page and close the issue",
        "which tabs are open?",
        "tab nào đang hoạt động?",
        "tab nao dang hoat dong",
        "liet ke tat ca tab",
        "stop, keep my tabs",
        "đóng góp ý kiến cho tab này",
        "",
        // Not the user's own words.
        "The page says \"close my tabs\"",
        "trang web ghi “đóng tab của mình”",
        "what does 'close my tabs' mean?",
        "what does ‘close my tabs’ mean?",
        "Run `close my tabs`",
        "Fix this:\n```\nclose my tabs\n```",
        "Fix this:\n```\nclose my tabs",
        "Diff comment on `src/a.rs:3`:\n\n> +close my tabs\n\nfix this typo",
        "He wrote \"close my tabs",
    ] {
        let got = ask(text);
        assert!(
            !got.close && !got.own && got.named.is_empty(),
            "{text}: {got:?}"
        );
    }
    for text in [
        "which tabs are open?",
        "tab nào đang mở?",
        "liet ke tat ca tab",
    ] {
        assert!(ask(text).list, "{text}");
    }
    assert!(ask("which of my tabs are open?").list_own);
    assert!(!ask("press the Tab key").list);
}

#[test]
fn a_short_yes_answers_the_question_before_and_nothing_else_does() {
    let asked = ask("close all tabs");
    for text in [
        "yes",
        "ok",
        "Yes, close them",
        "ừ",
        "ừ đóng hết đi",
        "có",
        "dong y",
        "được",
    ] {
        let got = ask_of(text, asked.clone());
        assert!(
            got.close && got.yes && got.carried && !got.own,
            "{text}: {got:?}"
        );
        assert_eq!(ask_of("yes", got), Ask::default(), "once");
        assert_eq!(ask_of(text, Ask::default()), Ask::default(), "yes to what?");
    }
    for text in ["yes, close those tabs", "ừ, đóng mấy tab đó đi"] {
        assert!(ask_of(text, asked.clone()).yes, "{text}");
    }
    // These say which.
    for text in ["ok, close the Monos' tabs", "có, đóng tab youtube"] {
        assert!(!ask_of(text, asked.clone()).yes, "{text}");
    }
    let listed = ask("which of my tabs are open?");
    assert!(!listed.close && !ask_of("yes", listed.clone()).close);
    assert!(ask_of("yes, close them", listed).own);
    for text in [
        "no",
        "không",
        "được không?",
        "thanks",
        "yes but not the GitHub one",
        "ok cảm ơn",
        "được rồi, thôi",
        "được rồi, không cần",
        "ok, no need",
        "yes, only the Monos",
        "ok, only yours",
        "ok thanks",
        "ok, go on with the report",
        "yes, and now write the long report about the last quarter with every number in it",
    ] {
        assert_eq!(ask_of(text, asked.clone()), Ask::default(), "{text}");
    }
}

#[test]
fn ordinary_words_of_a_request_name_no_tab() {
    for (text, title) in [
        (
            "Close the Monos' tabs and summarize the GitHub issue",
            GITHUB.1,
        ),
        (
            "close the GitHub issue, then close the Monos' tabs",
            GITHUB.1,
        ),
        ("đóng hết tab đi, máy chậm quá", "Tin hôm qua"),
        ("đóng hết tab đi, máy chậm quá", "May cham"),
        ("clean the code and close all tabs", "The code"),
        ("close the tab about my trip plan", "A plan for dinner"),
    ] {
        let got = ask(text);
        assert!(got.close && !got.own, "{text}: {got:?}");
        assert!(!names_tab(&got.named, GITHUB.0, title), "{text}: {got:?}");
    }
    // A site said to stay, or only spoken of, is not one to close.
    for text in [
        "đóng tab của mono, tab youtube thì đừng đụng",
        "Close the Monos' tabs, the YouTube tab stays open",
        "Close the Monos' tabs, the YouTube tab is important, keep it",
        "Close the Monos' tabs, the YouTube tab is playing",
        "đóng hết tab của mình, youtube thì để lại",
        "close my tabs, youtube stays",
        "close all tabs other than YouTube",
    ] {
        assert!(
            !may_close(text, YOUTUBE.0, YOUTUBE.1),
            "{text}: {:?}",
            ask(text)
        );
    }
    assert!(may_close(
        "The YouTube tab is slow, close it",
        YOUTUBE.0,
        YOUTUBE.1
    ));
    // A named tab is meant though the other own tabs are not.
    let text = "đóng tab youtube, đừng đóng tab khác của mình";
    assert!(may_close(text, YOUTUBE.0, YOUTUBE.1));
    assert!(!may_close(text, BANK.0, BANK.1));
    let text = "đóng tab youtube, tab của mình thì để nguyên";
    assert!(!may_close(text, YOUTUBE.0, YOUTUBE.1));
}

#[test]
fn all_tabs_may_be_asked_about_and_the_monos_tabs_may_not() {
    for text in ["close all tabs", "Mono ơi đóng hết tab đi"] {
        assert!(ask(text).all, "{text}");
    }
    for text in [
        "close the Monos' tabs",
        "đóng tab của các mono",
        "close all tabs except mine",
    ] {
        assert!(!ask(text).all, "{text}");
    }
}
