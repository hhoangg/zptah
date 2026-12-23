//! What the user turned off or changed for structured site reads (Settings > Browser > Site
//! adapters), enforced by the upstream: the Mono's switch, one adapter, a public channel, the
//! defaults an adapter runs with, and the health each read leaves behind. Replies come from a fake
//! fetcher: nothing goes to the network.
use super::act_tests::*;
use super::tests::*;
use crate::mono::browser::gate::{Policy, Upstream};
use crate::mono::browser::sites::channels::{ToolOutput, Tools, YTDLP_VERSION};
use crate::mono::browser::sites::rules::{self, HealthState};
use crate::mono::browser::sites::{
    file_hash, Adapter, Fetcher, PublicCall, Raw, Registry, SiteError, SiteRules,
};
use crate::mono::browser::BrowserLevel;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Two adapters on one site (`zrules`): the second has a defaulted argument.
const LIST: &str = r#"
schema = 1
command = "zrules.list"
version = "1.0.0"
summary = "Items"
origins = ["api.zrules.example"]
channel = ["public"]
required = ["title"]

[limit]
default = 3
max = 5

[public]
kind = "http"
url = "https://api.zrules.example/list?n={limit}"
select = "$.hits[*]"

[fields]
title = "string"

[check]
min_count = 2
required = ["title"]
"#;

const LANG: &str = r#"
schema = 1
command = "zrules.words"
version = "1.0.0"
summary = "Words in a language"
origins = ["api.zrules.example"]
channel = ["public"]
required = ["title"]

[args.lang]
type = "string"
pattern = '[a-z]{2}'
default = "en"

[public]
kind = "http"
url = "https://api.zrules.example/words?lang={lang}&n={limit}"
select = "$.hits[*]"

[fields]
title = "string"
"#;

const OTHER: &str = r#"
schema = 1
command = "zother.list"
version = "1.0.0"
summary = "Items elsewhere"
origins = ["api.zother.example"]
channel = ["public"]

[public]
kind = "http"
url = "https://api.zother.example/list"
select = "$.hits[*]"

[fields]
title = "string"
"#;

struct Fetch {
    reply: Mutex<Result<Raw, SiteError>>,
    calls: AtomicUsize,
    seen: Mutex<Vec<PublicCall>>,
}
impl Fetcher for Fetch {
    fn fetch(&self, _adapter: &Adapter, call: &PublicCall) -> Result<Raw, SiteError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.seen.lock().unwrap().push(call.clone());
        // The reply comes from the address asked for.
        self.reply.lock().unwrap().clone().map(|mut raw| {
            raw.url = call.url().to_owned();
            raw
        })
    }
}

fn reply(titles: &[&str]) -> Result<Raw, SiteError> {
    let hits: Vec<Value> = titles.iter().map(|t| json!({"title": t})).collect();
    Ok(Raw {
        status: 200,
        body: json!({"hits": hits}).to_string(),
        url: "https://api.zrules.example/list".into(),
        retry_after_s: None,
    })
}

fn registry() -> Arc<Registry> {
    let files = [
        ("zrules/list.toml", LIST),
        ("zrules/words.toml", LANG),
        ("zother/list.toml", OTHER),
    ];
    let mut approved = serde_json::Map::new();
    for (_, text) in files {
        approved.insert(Adapter::load(text).unwrap().command, json!(file_hash(text)));
    }
    Arc::new(Registry::build(
        &files,
        &json!({"adapters": approved}).to_string(),
    ))
}

fn rigged(rules: SiteRules, answer: Result<Raw, SiteError>) -> (Act, Arc<Fetch>) {
    let a = act_with(BrowserLevel::ReadOnly, no_limits());
    let fetch = Arc::new(Fetch {
        reply: Mutex::new(answer),
        calls: AtomicUsize::new(0),
        seen: Mutex::new(Vec::new()),
    });
    a.up.set_sites(registry(), fetch.clone());
    a.up.policy_changed(&Policy::ardia(BrowserLevel::ReadOnly, vec![]).with_site(rules));
    (a, fetch)
}

fn envelope(text: &str) -> Value {
    let start = text
        .find('{')
        .unwrap_or_else(|| panic!("no envelope: {text}"));
    serde_json::from_str(&text[start..]).unwrap_or_else(|e| panic!("{e}: {text}"))
}

fn off(command: &str) -> SiteRules {
    SiteRules {
        adapters: [(command.to_owned(), false)].into(),
        ..Default::default()
    }
}

#[test]
fn nothing_chosen_means_every_read_runs() {
    let (a, fetch) = rigged(SiteRules::default(), reply(&["One"]));
    let (error, text) = a.call("site_read", json!({"command": "zrules.list"}));
    assert!(!error, "{text}");
    assert_eq!(fetch.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_mono_with_site_reads_off_gets_a_clear_error_and_nothing_is_fetched() {
    let (a, fetch) = rigged(
        SiteRules {
            reads_off: true,
            ..Default::default()
        },
        reply(&["One"]),
    );
    let (error, text) = a.call("site_read", json!({"command": "zrules.list"}));
    assert!(error);
    let e = envelope(&text);
    assert_eq!(e["ok"], false);
    assert_eq!(e["error"]["code"], "disabled", "{text}");
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Site adapters"),
        "{text}"
    );
    assert_eq!(fetch.calls.load(Ordering::SeqCst), 0);
    let (_, check) = a.call("site_check", json!({"command": "zrules.list"}));
    assert_eq!(envelope(&check)["error"]["code"], "disabled", "{check}");
    let (_, list) = a.call("site_list", json!({}));
    let list = envelope(&list);
    assert!(list["note"].as_str().unwrap().contains("turned off"));
    assert!(list["commands"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["enabled"] == false));
}

#[test]
fn one_adapter_off_refuses_only_that_adapter() {
    let (a, fetch) = rigged(off("zrules.list"), reply(&["One"]));
    let (error, text) = a.call("site_read", json!({"command": "zrules.list"}));
    assert!(error);
    assert_eq!(envelope(&text)["error"]["code"], "disabled", "{text}");
    assert_eq!(fetch.calls.load(Ordering::SeqCst), 0);
    // Its sibling and another site still read.
    let (error, text) = a.call("site_read", json!({"command": "zrules.words"}));
    assert!(!error, "{text}");
    let (error, text) = a.call("site_read", json!({"command": "zother.list"}));
    assert!(!error, "{text}");
    let (_, list) = a.call("site_list", json!({}));
    let list = envelope(&list);
    let enabled = |name: &str| {
        list["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["command"] == name)
            .map(|c| c["enabled"].clone())
    };
    assert_eq!(enabled("zrules.list"), Some(json!(false)));
    assert_eq!(enabled("zrules.words"), Some(json!(true)));
}

#[test]
fn a_public_channel_off_refuses_every_adapter_of_that_site() {
    let rules = SiteRules {
        channels: [("zrules".to_owned(), false)].into(),
        ..Default::default()
    };
    let (a, fetch) = rigged(rules, reply(&["One"]));
    for command in ["zrules.list", "zrules.words"] {
        let (error, text) = a.call("site_read", json!({"command": command}));
        assert!(error, "{text}");
        let e = envelope(&text);
        assert_eq!(e["error"]["code"], "disabled", "{text}");
        assert!(e["error"]["message"]
            .as_str()
            .unwrap()
            .contains("public channel"));
    }
    assert_eq!(fetch.calls.load(Ordering::SeqCst), 0);
    let (error, _) = a.call("site_read", json!({"command": "zother.list"}));
    assert!(!error, "another site is not affected");
}

#[test]
fn a_mono_choice_wins_over_the_global_one() {
    let global = off("zrules.list");
    let on = SiteRules {
        adapters: [("zrules.list".to_owned(), true)].into(),
        ..Default::default()
    };
    assert!(!SiteRules::default().adapter_on(&global, "zrules.list"));
    assert!(on.adapter_on(&global, "zrules.list"));
    assert!(SiteRules::default().adapter_on(&global, "zrules.words"));
    let chan = SiteRules {
        channels: [("hn".to_owned(), false)].into(),
        ..Default::default()
    };
    assert!(!SiteRules::default().channel_on(&chan, "hn"));
    assert!(SiteRules {
        channels: [("hn".to_owned(), true)].into(),
        ..Default::default()
    }
    .channel_on(&chan, "hn"));
}

#[test]
fn saved_defaults_set_the_limit_and_an_argument_the_call_left_out() {
    let list = Adapter::load(LIST).unwrap();
    let words = Adapter::load(LANG).unwrap();
    let mut rules = SiteRules::default();
    rules.set_option(&list, "limit", "2").unwrap();
    rules.set_option(&words, "lang", "vi").unwrap();
    let (a, fetch) = rigged(rules, reply(&["One", "Two", "Three"]));
    let (error, text) = a.call("site_read", json!({"command": "zrules.list"}));
    assert!(!error, "{text}");
    assert_eq!(envelope(&text)["meta"]["count"], 2, "{text}");
    let (error, text) = a.call("site_read", json!({"command": "zrules.words"}));
    assert!(!error, "{text}");
    // A value the call names beats the saved one.
    let (_, text) = a.call(
        "site_read",
        json!({"command": "zrules.words", "args": {"lang": "fr"}, "limit": 1}),
    );
    assert_eq!(envelope(&text)["meta"]["count"], 1, "{text}");
    let seen: Vec<String> = fetch
        .seen
        .lock()
        .unwrap()
        .iter()
        .map(|c| c.url().to_owned())
        .collect();
    assert_eq!(seen[0], "https://api.zrules.example/list?n=2");
    assert!(seen[1].contains("lang=vi"), "{seen:?}");
    assert!(seen[2].contains("lang=fr"), "{seen:?}");
}

#[test]
fn options_are_checked_and_an_adapters_own_default_clears_them() {
    let list = Adapter::load(LIST).unwrap();
    let words = Adapter::load(LANG).unwrap();
    let mut rules = SiteRules::default();
    assert!(
        rules.set_option(&list, "limit", "9").is_err(),
        "over the max"
    );
    assert!(rules.set_option(&list, "limit", "0").is_err());
    assert!(rules.set_option(&list, "limit", "many").is_err());
    assert!(
        rules.set_option(&words, "lang", "english").is_err(),
        "pattern"
    );
    assert!(rules.set_option(&words, "nope", "x").is_err());
    assert!(rules.options.is_empty());
    rules.set_option(&list, "limit", " 4 ").unwrap();
    assert_eq!(rules.options["zrules.list"]["limit"], "4");
    rules.set_option(&list, "limit", "3").unwrap();
    assert!(
        rules.options.is_empty(),
        "the adapter's own default is no setting"
    );
}

#[test]
fn a_mono_can_set_the_adapters_own_default_over_a_different_global_one() {
    let list = Adapter::load(LIST).unwrap();
    let reg = registry();
    let mut global = SiteRules::default();
    global.set_option(&list, "limit", "4").unwrap();
    // The Mono sets the adapter's own default (3): that is not "follow the global 4".
    let mut mono = SiteRules::default();
    mono.set_option_over(&global, &list, "limit", "3").unwrap();
    assert_eq!(mono.options["zrules.list"]["limit"], "3");
    assert_eq!(
        mono.exceptions(&global, &reg).options,
        [("zrules.list".to_owned(), "limit".to_owned())]
    );
    mono.keep_exceptions(&global, &reg);
    assert_eq!(mono.option(&global, "zrules.list", "limit"), Some("3"));
    // The value the global rules say (even spelled differently) is no exception, and an empty
    // value follows the global rules again.
    mono.set_option_over(&global, &list, "limit", " 04 ")
        .unwrap();
    assert!(mono.options.is_empty(), "same as the global value");
    mono.set_option_over(&global, &list, "limit", "5").unwrap();
    mono.set_option_over(&global, &list, "limit", "").unwrap();
    assert!(mono.options.is_empty(), "empty follows the global value");
    // With no global value the adapter's own default is the one to equal.
    let none = SiteRules::default();
    let mut mono = SiteRules::default();
    mono.set_option_over(&none, &list, "limit", "3").unwrap();
    assert!(mono.options.is_empty());
    // A bad value is still refused.
    assert!(mono.set_option_over(&global, &list, "limit", "9").is_err());
}

/// A personal list (one `read_warning` marks "Private:") can hold fewer than three items for a
/// new account, and `site_check` stores a miss in the shared Health, so its `[check]` needs one.
#[test]
fn private_lists_need_only_one_item_to_pass_their_check() {
    let reg = Registry::bundled();
    let mut found = 0;
    for adapter in reg.all() {
        let command = adapter.command.as_str();
        let private = rules::read_warning(command).is_some_and(|w| w.starts_with("Private:"));
        if private {
            found += 1;
            if let Some(check) = adapter.check.as_ref() {
                assert_eq!(
                    check.min_count, 1,
                    "{command}: a personal list may be short"
                );
            }
        }
    }
    assert!(found >= 8, "the private lists are found: {found}");
}

/// `site_check` runs `[check]` on a live page and stores a failure in the shared Health. A list
/// only its owner can open (saved, upvoted, bookmarks, connections) fails for every other
/// account, so a `[check]` that names a fixed account would show a sound adapter as broken: such
/// a read has no `[check]` page, and `site_check` says so.
#[test]
fn no_owner_only_read_checks_a_fixed_account() {
    let reg = Registry::bundled();
    // Derived from `read_warning`, so the next private list cannot slip past: every read marked
    // "Private:" is owner-only.
    let mut owner_only = 0;
    for adapter in reg.all() {
        let command = adapter.command.as_str();
        if rules::read_warning(command).is_some_and(|w| w.starts_with("Private:")) {
            owner_only += 1;
            assert!(
                adapter.check.as_ref().is_none_or(|c| c.args.is_empty()),
                "{command}: an owner-only read must not check a fixed account"
            );
        }
    }
    assert!(owner_only >= 8, "the private lists are found: {owner_only}");
    // Reads of one post, job or thread by id have no known long-lived public id either. Derived,
    // so the next id-based browser read cannot slip past: a browser-only read whose `[check]`
    // sets `id` or `thread` has no `[check]`. `youtube.playlist` is the one real id (the uploads
    // list of a public channel, which stays open).
    let mut by_id = 0;
    for adapter in reg.all() {
        let browser_only = adapter.channels == [crate::mono::browser::sites::ChannelKind::Browser];
        let command = adapter.command.as_str();
        if browser_only && (adapter.args.contains_key("id") || adapter.args.contains_key("thread"))
        {
            by_id += 1;
            assert!(
                command == "youtube.playlist" || adapter.check.is_none(),
                "{command}: no placeholder id as a check page"
            );
        }
    }
    assert!(by_id >= 6, "the by-id browser reads are found: {by_id}");
    for command in [
        "twitter.thread",
        "linkedin.job_detail",
        "gmail.thread",
        "upwork.detail",
        "indeed.job",
    ] {
        assert!(reg.get(command).unwrap().check.is_none(), "{command}");
    }
}

#[test]
fn private_list_reads_carry_a_warning_and_public_ones_do_not() {
    use crate::mono::browser::sites::rules::read_warning;
    let reg = Registry::bundled();
    let warned = [
        "linkedin.connections",
        "instagram.saved",
        "reddit.saved",
        "reddit.upvoted",
        "twitter.bookmarks",
        "youtube.history",
        "youtube.watch_later",
        "youtube.subscriptions",
    ];
    for command in warned {
        let adapter = reg
            .get(command)
            .unwrap_or_else(|| panic!("{command} is bundled"));
        assert!(!adapter.default_on, "{command} ships off");
        assert!(
            read_warning(command).is_some_and(|w| w.starts_with("Private:")),
            "{command}"
        );
    }
    for command in [
        "hn.top",
        "linkedin.profile",
        "reddit.thread",
        "twitter.search",
    ] {
        assert!(read_warning(command).is_none(), "{command}");
    }
}

#[test]
fn normalize_drops_unknown_commands_channels_and_bad_options() {
    let mut rules = SiteRules {
        reads_off: true,
        adapters: [
            ("nope.x".to_owned(), false),
            ("zrules.list".to_owned(), false),
        ]
        .into(),
        channels: [("nowhere".to_owned(), false), ("hn".to_owned(), false)].into(),
        options: [(
            "zrules.list".to_owned(),
            [("limit".to_owned(), "99".to_owned())].into(),
        )]
        .into(),
    };
    rules.normalize(&registry());
    assert!(rules.reads_off, "the switch is kept");
    assert_eq!(rules.adapters.len(), 1);
    assert_eq!(rules.channels.keys().collect::<Vec<_>>(), ["hn"]);
    assert!(rules.options.is_empty());
}

#[test]
fn the_global_rules_roundtrip_through_their_saved_text() {
    let mut global = SiteRules {
        reads_off: true,
        adapters: [("hn.top".to_owned(), false)].into(),
        channels: [("youtube".to_owned(), false)].into(),
        ..Default::default()
    };
    let text = serde_json::to_string(&global).unwrap();
    global.reads_off = false;
    assert_eq!(SiteRules::parse(&text), global);
    assert_eq!(SiteRules::parse("not json"), SiteRules::default());
}

#[test]
fn reads_leave_their_health_behind_and_a_disabled_read_leaves_none() {
    let (a, fetch) = rigged(SiteRules::default(), reply(&["One"]));
    let (error, _) = a.call("site_read", json!({"command": "zrules.list"}));
    assert!(!error);
    let health = rules::health_of("zrules.list").unwrap();
    assert_eq!(health.state, HealthState::Ok);
    assert!(health.at_ms > 0);
    // The reply loses its shape.
    *fetch.reply.lock().unwrap() = Ok(Raw {
        status: 200,
        body: json!({"hits": [{"other": 1}]}).to_string(),
        url: "https://api.zrules.example/list".into(),
        retry_after_s: None,
    });
    let (error, _) = a.call("site_read", json!({"command": "zrules.list"}));
    assert!(error);
    assert_eq!(
        rules::health_of("zrules.list").unwrap().state,
        HealthState::Changed
    );
    // The tool is missing.
    *fetch.reply.lock().unwrap() = Err(SiteError::new(
        crate::mono::browser::sites::ErrorCode::Unavailable,
        "yt-dlp is not installed",
    ));
    let _ = a.call("site_read", json!({"command": "zrules.list"}));
    let health = rules::health_of("zrules.list").unwrap();
    assert_eq!(health.state, HealthState::Unavailable);
    assert!(health.detail.contains("yt-dlp"));
    // A read the user turned off says nothing about the adapter.
    let (b, _) = rigged(off("zrules.list"), reply(&["One"]));
    let _ = b.call("site_read", json!({"command": "zrules.list"}));
    assert_eq!(
        rules::health_of("zrules.list").unwrap().state,
        HealthState::Unavailable
    );
}

#[test]
fn a_check_without_a_mono_records_ok_changed_and_unavailable() {
    let registry = registry();
    let fetch = |answer| {
        Arc::new(Fetch {
            reply: Mutex::new(answer),
            calls: AtomicUsize::new(0),
            seen: Mutex::new(Vec::new()),
        })
    };
    let ok =
        rules::check_public(&registry, fetch(reply(&["a", "b"])).as_ref(), "zrules.list").unwrap();
    assert_eq!(ok.state, HealthState::Ok);
    let changed = rules::check_public(
        &registry,
        fetch(reply(&["only one"])).as_ref(),
        "zrules.list",
    )
    .unwrap();
    assert_eq!(changed.state, HealthState::Changed);
    assert!(changed.detail.contains("at least 2"), "{}", changed.detail);
    let down = fetch(Err(SiteError::new(
        crate::mono::browser::sites::ErrorCode::Timeout,
        "too slow",
    )));
    let down = rules::check_public(&registry, down.as_ref(), "zrules.list").unwrap();
    assert_eq!(down.state, HealthState::Unavailable);
    assert_eq!(
        rules::health_of("zrules.list").unwrap().state,
        HealthState::Unavailable
    );
    // No check page, or an unknown command, is an error and records nothing new.
    assert!(rules::check_public(&registry, fetch(reply(&[])).as_ref(), "zrules.words").is_err());
    assert!(rules::check_public(&registry, fetch(reply(&[])).as_ref(), "nope.x").is_err());
}

struct FakeTools {
    installed: Vec<&'static str>,
    printed: String,
}
impl Tools for FakeTools {
    fn find(&self, name: &str) -> Option<std::path::PathBuf> {
        self.installed
            .contains(&name)
            .then(|| std::path::PathBuf::from(name))
    }
    fn run(
        &self,
        _program: &std::path::Path,
        _args: &[String],
        _dir: &std::path::Path,
        _env: &[(&str, String)],
        _timeout: std::time::Duration,
    ) -> Result<ToolOutput, SiteError> {
        Ok(ToolOutput {
            code: Some(0),
            stdout: format!("{}\n", self.printed),
            stderr: String::new(),
        })
    }
}

#[test]
fn the_tool_status_names_the_yt_dlp_version() {
    let status = |installed: Vec<&'static str>, printed: &str| {
        rules::tool_status(&FakeTools {
            installed,
            printed: printed.to_owned(),
        })
    };
    let none = status(vec![], "");
    assert_eq!(none.ytdlp, rules::YtDlp::Missing);
    let pinned = status(vec!["yt-dlp"], YTDLP_VERSION);
    assert_eq!(pinned.ytdlp, rules::YtDlp::Pinned(YTDLP_VERSION.into()));
    let other = status(vec!["yt-dlp"], "2020.01.01");
    assert_eq!(other.ytdlp, rules::YtDlp::Other("2020.01.01".into()));
}

// ---- reads that need a login ship off ----

#[test]
fn a_read_that_needs_a_login_is_off_until_turned_on_and_a_mono_can_turn_it_on() {
    let registry = Registry::bundled();
    let page = include_str!("../sites/fixtures/twitter/timeline/page.txt");
    let fetch = Arc::new(Fetch {
        reply: Mutex::new(reply(&[])),
        calls: AtomicUsize::new(0),
        seen: Mutex::new(Vec::new()),
    });
    let a = act_with(BrowserLevel::ReadOnly, no_limits());
    a.up.set_sites(registry.clone(), fetch.clone());
    a.up.policy_changed(&Policy::ardia(BrowserLevel::ReadOnly, vec![]));
    a.r.runner.lock().snapshot = Some(page.to_owned());
    // Nobody chose: it is off, and nothing was opened.
    let (error, text) = a.call("site_read", json!({"command": "twitter.timeline"}));
    assert!(error, "{text}");
    assert_eq!(envelope(&text)["error"]["code"], "disabled", "{text}");
    assert_eq!(a.r.runner.count("tabs open"), 0);
    let (_, list) = a.call("site_list", json!({"site": "twitter"}));
    let commands = envelope(&list)["commands"].as_array().unwrap().clone();
    assert!(!commands.is_empty());
    assert!(commands.iter().all(|c| c["enabled"] == false
        && c["default_enabled"] == false
        && c["login"] == "required"));
    // The Mono turns that one on: it reads in its own tab. Another one stays off.
    let on = SiteRules {
        adapters: [("twitter.timeline".to_owned(), true)].into(),
        ..Default::default()
    };
    a.up.policy_changed(&Policy::ardia(BrowserLevel::ReadOnly, vec![]).with_site(on.clone()));
    let (error, text) = a.call("site_read", json!({"command": "twitter.timeline"}));
    assert!(!error, "{text}");
    assert_eq!(envelope(&text)["ok"], true, "{text}");
    assert_eq!(a.r.runner.count("tabs open"), 1);
    let (error, text) = a.call("site_read", json!({"command": "twitter.bookmarks"}));
    assert!(error, "{text}");
    assert_eq!(envelope(&text)["error"]["code"], "disabled", "{text}");
    // As a choice it differs from the default (off), so it is an exception; turning it off again
    // says what the default says and is none.
    let none = SiteRules::default();
    assert_eq!(
        on.exceptions(&none, &registry).adapters,
        ["twitter.timeline"]
    );
    let off = SiteRules {
        adapters: [("twitter.timeline".to_owned(), false)].into(),
        ..Default::default()
    };
    assert!(off.exceptions(&none, &registry).is_empty());
    assert!(!none.adapter_on(&none, "twitter.timeline"));
    assert!(none.adapter_on(&none, "hn.top"));
}
