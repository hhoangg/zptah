//! The adapter loader, the JSON path, extraction, shaping and rendering, the registry against the
//! manifest, and the bundled adapters against their fixtures (no network: every reply is a file
//! under `sites/fixtures/`).
use super::*;
use std::path::{Path, PathBuf};

/// A small public adapter the tests change one line of at a time.
pub(crate) const DEMO: &str = r#"
schema = 1
command = "demo.list"
version = "1.0.0"
summary = "Items of the demo site"
origins = ["api.demo.example"]
channel = ["public"]
required = ["title"]

[limit]
default = 2
max = 5

[args.query]
type = "string"
pattern = '[a-z ]{1,20}'

[public]
kind = "http"
url = "https://api.demo.example/search?q={query}&n={limit}"
select = "$.hits[*]"
map = { score = "$.points", author = "$.by.name" }

[fields]
title = "string"
score = "int"
author = "string"
link = "url"
body = "text"

[check]
args = { query = "rust" }
min_count = 2
required = ["title", "score"]
"#;

pub(crate) fn demo() -> Adapter {
    Adapter::load(DEMO).unwrap()
}

fn with(line_old: &str, line_new: &str) -> String {
    assert!(DEMO.contains(line_old), "{line_old}");
    DEMO.replacen(line_old, line_new, 1)
}

fn refused(text: &str) -> String {
    Adapter::load(text).expect_err("refused")
}

// ---- the loader ----

#[test]
fn a_valid_adapter_loads_with_its_hash_limits_and_fields() {
    let a = demo();
    assert_eq!(a.command, "demo.list");
    assert_eq!(a.site, "demo");
    assert_eq!(a.default_limit, 2);
    assert_eq!(a.max_limit, 5);
    assert_eq!(a.hash, file_hash(DEMO));
    assert!(a.hash.starts_with("sha256:") && a.hash.len() == 7 + 64);
    assert_eq!(
        a.fields.keys().cloned().collect::<Vec<_>>(),
        ["author", "body", "link", "score", "title"]
    );
}

#[test]
fn the_loader_refuses_write_verbs_and_unknown_keys() {
    for (old, new) in [
        ("[fields]", "click = \"button.submit\"\n[fields]"),
        ("[fields]", "[fill]\nfield = \"x\"\n[fields]"),
        ("[fields]", "eval = \"document.cookie\"\n[fields]"),
        ("[fields]", "[script]\nsource = \"x\"\n[fields]"),
        (
            "select = \"$.hits[*]\"",
            "select = \"$.hits[*]\"\nmethod = \"POST\"",
        ),
        (
            "kind = \"http\"",
            "kind = \"http\"\nheaders = { Cookie = \"a\" }",
        ),
    ] {
        let why = refused(&with(old, new));
        assert!(why.contains("not a valid adapter"), "{new}: {why}");
    }
}

#[test]
fn a_read_that_needs_a_login_is_browser_only_and_ships_off() {
    let browser_login = r#"
schema = 1
command = "demo.feed"
version = "1.0.0"
summary = "A signed-in feed"
origins = ["feed.demo.example"]
login = "required"
default_enabled = false
channel = ["browser"]

[browser]
open = "https://feed.demo.example/home"
read = "snapshot"
pattern = '(?m)^[ \t]*- link "(?P<title>[^"\n]+)"'

[fields]
title = "string"
"#;
    let a = Adapter::load(browser_login).unwrap();
    assert!(!a.default_on);
    assert_eq!(a.login, Login::Required);
    // On unless the file says otherwise.
    assert!(demo().default_on);
    // Without `default_enabled = false`, or with a public channel, it is refused.
    let why = refused(&browser_login.replace("default_enabled = false\n", ""));
    assert!(why.contains("ships off"), "{why}");
    let why = refused(
        &browser_login
            .replace("login = \"required\"", "login = \"optional\"")
            .replace("default_enabled = false\n", ""),
    );
    assert!(why.contains("ships off"), "{why}");
    let why = refused(&with(
        "channel = [\"public\"]",
        "login = \"required\"\ndefault_enabled = false\nchannel = [\"public\"]",
    ));
    assert!(why.contains("browser channel only"), "{why}");
}

/// A browser-only read of `command` on `origin`, `login` as given, with `extra` lines before the
/// channel.
fn browser_read(command: &str, origin: &str, login: &str, extra: &str) -> String {
    format!(
        r#"
schema = 1
command = "{command}"
version = "1.0.0"
summary = "A page read in the user's tab"
origins = ["{origin}"]
login = "{login}"
{extra}channel = ["browser"]

[browser]
open = "https://{origin}/home"
read = "snapshot"
pattern = '(?m)^[ \t]*- link "(?P<title>[^"\n]+)"'

[fields]
title = "string"
"#
    )
}

#[test]
fn a_browser_only_read_on_a_site_with_login_reads_must_ship_off() {
    let origin = "feed.demo.example";
    let login = browser_read("demo.feed", origin, "required", "default_enabled = false\n");
    let on = browser_read("demo.open", origin, "none", "");
    let off = browser_read("demo.quiet", origin, "none", "default_enabled = false\n");
    let elsewhere = browser_read("other.page", "other.demo.example", "none", "");
    let manifest = |files: &[(&str, &str)]| {
        let adapters: serde_json::Map<String, Value> = files
            .iter()
            .map(|(path, text)| {
                let command = path.trim_end_matches(".toml").replacen('/', ".", 1);
                (command, json!(file_hash(text)))
            })
            .collect();
        json!({ "adapters": adapters }).to_string()
    };
    let files = [
        ("demo/feed.toml", login.as_str()),
        ("demo/open.toml", on.as_str()),
        ("demo/quiet.toml", off.as_str()),
        ("other/page.toml", elsewhere.as_str()),
    ];
    let r = Registry::build(&files, &manifest(&files));
    assert!(r.get("demo.feed").is_some());
    assert!(r.get("demo.quiet").is_some(), "off is allowed");
    assert!(
        r.get("other.page").is_some(),
        "no login read shares its origin"
    );
    assert!(
        r.get("demo.open").is_none(),
        "on, on a site with a login read"
    );
    let refusal = r.refused("demo.open").expect("listed as refused");
    assert!(refusal.reason.contains("ships off"), "{}", refusal.reason);
    // Without the login read on that origin the same file loads.
    let alone = [("demo/open.toml", on.as_str())];
    assert!(Registry::build(&alone, &manifest(&alone))
        .get("demo.open")
        .is_some());
}

#[test]
fn the_bundled_browser_reads_on_sites_with_accounts_ship_off() {
    let registry = Registry::bundled();
    assert!(
        registry.refused_all().is_empty(),
        "{:#?}",
        registry.refused_all()
    );
    for command in [
        "youtube.search",
        "youtube.playlist",
        "youtube.channel",
        "medium.user",
        "medium.search",
        "medium.tag",
        "indeed.job",
        "indeed.search",
        "producthunt.browse",
        "producthunt.today",
        "gmail.search",
        "gmail.thread",
    ] {
        let a = registry.get(command).unwrap_or_else(|| panic!("{command}"));
        assert!(!a.default_on, "{command} ships off");
    }
    // The playlist is read in the user's own tab, so it must not call itself public.
    assert!(!registry
        .get("youtube.playlist")
        .unwrap()
        .summary
        .contains("public"));
}

#[test]
fn the_gmail_reads_take_the_account_number_and_default_to_the_first() {
    let registry = Registry::bundled();
    for (command, args) in [
        ("gmail.search", json!({"query": "in:inbox"})),
        ("gmail.thread", json!({"thread": "FMfcgzGxRdAbCdEfGh"})),
        ("gmail.labels", json!({})),
    ] {
        let a = registry.get(command).unwrap();
        let first = a.check_args(&args).unwrap();
        assert_eq!(first["account"], "0", "{command}");
        let mut second = args.clone();
        second["account"] = json!("1");
        let given = a.check_args(&second).unwrap();
        assert_eq!(given["account"], "1", "{command}");
        let open = a.browser.as_ref().unwrap().open.clone();
        assert!(open.contains("/mail/u/{account}/"), "{command}: {open}");
        assert!(
            a.expand(&open, &given, 5).contains("/mail/u/1/"),
            "{command}"
        );
        for bad in ["a", "100", "../1", "1/2"] {
            let mut args = args.clone();
            args["account"] = json!(bad);
            assert!(a.check_args(&args).is_err(), "{command}: {bad}");
        }
    }
    assert!(rules::read_warning("gmail.search")
        .unwrap()
        .contains("Untrusted"));
    assert!(rules::read_warning("gmail.thread").is_some());
    assert!(rules::read_warning("gmail.labels").is_none());
}

#[test]
fn the_loader_refuses_origins_outside_the_adapter_and_sensitive_sites() {
    for (old, new, says) in [
        (
            "url = \"https://api.demo.example/",
            "url = \"https://evil.example/",
            "not in origins",
        ),
        (
            "url = \"https://api.demo.example/",
            "url = \"http://api.demo.example/",
            "must start with https://",
        ),
        (
            "url = \"https://api.demo.example/",
            "url = \"https://{query}.demo.example/",
            "written out",
        ),
        (
            "origins = [\"api.demo.example\"]",
            "origins = [\"*.demo.example\"]",
            "plain host",
        ),
        (
            "origins = [\"api.demo.example\"]",
            "origins = [\"api.demo.example:8443\"]",
            "plain host",
        ),
        (
            "origins = [\"api.demo.example\"]",
            "origins = [\"api.demo.example\", \"vietcombank.com.vn\"]",
            "sensitive",
        ),
    ] {
        let why = refused(&with(old, new));
        assert!(why.contains(says), "{new}: {why}");
    }
}

#[test]
fn the_loader_refuses_bad_args_fields_and_templates() {
    for (old, new, says) in [
        ("pattern = '[a-z ]{1,20}'", "pattern = '[a-z'", "not a valid regex"),
        ("q={query}", "q={nope}", "not an argument"),
        ("required = [\"title\"]", "required = [\"nope\"]", "not in [fields]"),
        (
            "map = { score = \"$.points\", author = \"$.by.name\" }",
            "map = { nope = \"$.x\" }",
            "not in [fields]",
        ),
        ("select = \"$.hits[*]\"", "select = \"$.hits[\"", "select"),
        ("schema = 1", "schema = 2", "schema"),
        ("command = \"demo.list\"", "command = \"Demo List\"", "<site>.<verb>"),
        ("version = \"1.0.0\"", "version = \"one\"", "semver"),
        ("channel = [\"public\"]", "channel = [\"public\", \"browser\"]", "[browser]"),
        ("channel = [\"public\"]", "channel = []", "channel is empty"),
        (
            "[check]\nargs = { query = \"rust\" }\nmin_count = 2\nrequired = [\"title\", \"score\"]",
            "[check]\nrequired = [\"nope\"]",
            "[check]",
        ),
    ] {
        let why = refused(&with(old, new));
        assert!(why.contains(says), "{new}: {why}");
    }
}

#[test]
fn a_browser_pattern_must_name_declared_fields_only() {
    let browser = with(
        "channel = [\"public\"]",
        "channel = [\"public\", \"browser\"]",
    ) + "\n[browser]\nopen = \"https://api.demo.example/top\"\nread = \"snapshot\"\npattern = '(?m)^- link \"(?P<title>[^\"]+)\"'\n";
    assert!(Adapter::load(&browser).is_ok());
    let bad = browser.replace("(?P<title>", "(?P<nope>");
    assert!(refused(&bad).contains("not in [fields]"));
    let no_group = browser.replace("(?P<title>[^\"]+)", "[^\"]+");
    assert!(refused(&no_group).contains("no named group"));
}

// ---- arguments ----

#[test]
fn arguments_are_typed_pattern_checked_and_never_start_with_a_dash() {
    let a = demo();
    assert_eq!(
        a.check_args(&json!({"query": "rust lang"})).unwrap()["query"],
        "rust lang"
    );
    for (args, says) in [
        (json!({}), "needs argument"),
        (json!({"query": "-rf"}), "must not start with `-`"),
        (json!({"query": "RUST"}), "expected form"),
        (json!({"query": "a\u{7}"}), "control"),
        (json!({"query": "x", "other": 1}), "no argument `other`"),
        (json!({"query": ["x"]}), "text or a number"),
        (json!("x"), "must be an object"),
    ] {
        let why = a.check_args(&args).unwrap_err();
        assert!(why.contains(says), "{args}: {why}");
    }
}

#[test]
fn values_are_percent_encoded_into_addresses_and_url_args_must_be_on_an_origin() {
    let a = demo();
    let args = a.check_args(&json!({"query": "a b"})).unwrap();
    assert_eq!(
        a.expand(a.public.as_ref().unwrap().url.as_deref().unwrap(), &args, 3),
        "https://api.demo.example/search?q=a%20b&n=3"
    );
    let url_adapter = with(
        "type = \"string\"\npattern = '[a-z ]{1,20}'",
        "type = \"url\"",
    )
    .replace(
        "url = \"https://api.demo.example/search?q={query}&n={limit}\"",
        "url = \"{query}.json\"",
    );
    let u = Adapter::load(&url_adapter).unwrap();
    assert!(u
        .check_args(&json!({"query": "https://api.demo.example/x"}))
        .is_ok());
    for bad in [
        "https://evil.example/x",
        "http://api.demo.example/x",
        "https://user@api.demo.example/x",
        "https://api.demo.example:444/x",
        "javascript:alert(1)",
    ] {
        assert!(u.check_args(&json!({"query": bad})).is_err(), "{bad}");
    }
}

#[test]
fn a_url_argument_may_only_start_an_address_and_is_never_put_into_a_query() {
    let in_query = with(
        "type = \"string\"\npattern = '[a-z ]{1,20}'",
        "type = \"url\"",
    )
    .replace(
        "url = \"https://api.demo.example/search?q={query}&n={limit}\"",
        "url = \"https://api.demo.example/search?q={query}\"",
    );
    let err = Adapter::load(&in_query).unwrap_err();
    assert!(err.contains("may only start the address"), "{err}");
    // The expansion encodes it anyway if one ever reaches it.
    let a = Adapter::load(
        &with(
            "type = \"string\"\npattern = '[a-z ]{1,20}'",
            "type = \"url\"",
        )
        .replace(
            "url = \"https://api.demo.example/search?q={query}&n={limit}\"",
            "url = \"{query}\"",
        ),
    )
    .unwrap();
    let mut args = BTreeMap::new();
    args.insert(
        "query".to_owned(),
        "https://api.demo.example/a?b=1&c=2".to_owned(),
    );
    assert_eq!(
        a.expand("{query}", &args, 1),
        "https://api.demo.example/a?b=1&c=2"
    );
    assert_eq!(
        a.expand("https://api.demo.example/s?q={query}", &args, 1),
        "https://api.demo.example/s?q=https%3A%2F%2Fapi.demo.example%2Fa%3Fb%3D1%26c%3D2"
    );
}

#[test]
fn a_raw_slash_argument_refuses_dot_segments() {
    let text = with(
        "pattern = '[a-z ]{1,20}'",
        "pattern = '[a-z./]{1,40}'\nraw_slash = true",
    );
    let a = Adapter::load(&text).unwrap();
    let ok = a.check_args(&json!({"query": "owner/repo"})).unwrap();
    assert_eq!(
        a.expand("https://api.demo.example/{query}", &ok, 1),
        "https://api.demo.example/owner/repo"
    );
    for bad in ["owner/../x", "./x", "owner//x"] {
        assert!(a.check_args(&json!({"query": bad})).is_err(), "{bad}");
    }
}

#[test]
fn wayback_refuses_an_address_that_could_carry_a_secret_to_archive_org() {
    let registry = Registry::bundled();
    let a = registry.get("archive.wayback").expect("bundled");
    for ok in [
        "example.com",
        "example.com/docs/page.html",
        "https://example.com/",
        "http://example.com/a/b",
        "https://medium.com/@someone/post",
        "example.com:8080/x",
    ] {
        assert!(a.check_args(&json!({"target": ok})).is_ok(), "{ok}");
    }
    for bad in [
        "https://example.com/page?token=abc",
        "example.com?x=1",
        "https://example.com/page#frag",
        "https://user:pass@example.com/",
        "user@example.com",
        "https://example.com/a b",
        "",
        &format!("example.com/{}", "a".repeat(300)),
    ] {
        assert!(a.check_args(&json!({"target": bad})).is_err(), "{bad}");
    }
}

// ---- JSON path ----

#[test]
fn the_json_path_selects_keys_indexes_wildcards_and_deep_keys() {
    let v = json!({"a": {"b": [{"c": 1}, {"c": 2}], "d": {"c": 3}}, "e": [[1, 2], [3]]});
    let sel =
        |p: &str| -> Vec<Value> { select_json(&v, p).unwrap().into_iter().cloned().collect() };
    assert_eq!(sel("$.a.b[*].c"), [json!(1), json!(2)]);
    assert_eq!(sel("$.a.b[1].c"), [json!(2)]);
    assert_eq!(sel("$['a']['d'].c"), [json!(3)]);
    assert_eq!(sel("$..c"), [json!(1), json!(2), json!(3)]);
    assert_eq!(sel("$.e[0][*]"), [json!(1), json!(2)]);
    assert_eq!(sel("a.d.c"), [json!(3)]);
    assert_eq!(sel("$"), std::slice::from_ref(&v));
    assert!(sel("$.nope").is_empty());
    for bad in ["$.", "$[", "$[x]", "$..", "$.a b"] {
        assert!(JsonPath::parse(bad).is_err(), "{bad}");
    }
}

// ---- extraction ----

fn raw(body: &str) -> Raw {
    Raw {
        status: 200,
        body: body.into(),
        url: "https://api.demo.example/search?q=rust".into(),
        retry_after_s: None,
    }
}

#[test]
fn items_are_typed_by_their_fields_and_cleaned() {
    let body = json!({"hits": [
        {"title": "Fast \u{200b}parsers", "points": "1,204", "by": {"name": "ada"}, "link": "/item/1", "body": "token: abc123secret"},
        {"title": "Second", "points": "not a number", "by": {"name": "bob"}, "link": "javascript:alert(1)", "body": "card 4111 1111 1111 1111"},
    ]})
    .to_string();
    let items = extract_items(&demo(), ChannelKind::Public, &raw(&body)).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0]["title"], "Fast parsers",
        "invisible characters removed"
    );
    assert_eq!(items[0]["score"], 1204);
    assert_eq!(items[0]["author"], "ada");
    assert_eq!(
        items[0]["link"], "https://api.demo.example/item/1",
        "resolved against the source"
    );
    assert!(
        !items[0]["body"].as_str().unwrap().contains("abc123secret"),
        "secret masked"
    );
    assert!(
        items[1].get("score").is_none(),
        "free text never fills a number"
    );
    assert!(items[1].get("link").is_none(), "only http(s) links");
    assert!(
        !items[1]["body"].as_str().unwrap().contains("4111"),
        "card masked"
    );
}

#[test]
fn a_reply_without_the_expected_shape_is_changed_but_no_results_is_not() {
    let a = demo();
    let changed = |body: &str| {
        extract_items(&a, ChannelKind::Public, &raw(body))
            .unwrap_err()
            .code
    };
    assert_eq!(changed("<html>not json</html>"), ErrorCode::Changed);
    assert_eq!(
        changed(r#"{"results": [{"title": "x"}]}"#),
        ErrorCode::Changed
    );
    // Most items miss the required title: the site changed.
    assert_eq!(
        changed(r#"{"hits": [{"name": "x"}, {"name": "y"}, {"title": "z"}]}"#),
        ErrorCode::Changed
    );
    let none = extract_items(&a, ChannelKind::Public, &raw(r#"{"hits": []}"#)).unwrap();
    assert!(none.is_empty());
}

#[test]
fn statuses_and_detectors_map_to_error_codes() {
    let mut a = demo();
    a.detect.login_required = Some(Detector {
        status: vec![],
        text: vec!["Sign in to continue".into()],
    });
    let code = |status: u16, body: &str| {
        let mut r = raw(body);
        r.status = status;
        r.retry_after_s = Some(30);
        detect(&a, &r)
    };
    let limited = code(429, "").unwrap();
    assert_eq!(limited.code, ErrorCode::RateLimited);
    assert_eq!(limited.retry_after_s, Some(30));
    assert_eq!(limited.json()["retry_after_s"], 30);
    assert_eq!(code(403, "").unwrap().code, ErrorCode::Waf);
    assert_eq!(code(404, "").unwrap().code, ErrorCode::NotFound);
    assert_eq!(code(500, "").unwrap().code, ErrorCode::Unavailable);
    assert_eq!(
        code(200, "please SIGN IN to continue").unwrap().code,
        ErrorCode::LoginRequired
    );
    assert!(code(200, "{}").is_none());
}

#[test]
fn atom_entries_and_vtt_passages_are_read() {
    let atom = r#"<feed><entry><id>http://arxiv.org/abs/1</id><title>A &amp; B
      paper</title><summary>Sum</summary><published>2026-01-01T00:00:00Z</published>
      <link href="http://arxiv.org/abs/1" rel="alternate"/><link title="pdf" href="http://arxiv.org/pdf/1"/>
      <author><name>Ada L</name></author><author><name>Bob K</name></author>
      <category term="cs.LG"/></entry><entry><title>Two</title></entry></feed>"#;
    let entries = extract::atom_entries(atom);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["title"], "A & B paper");
    assert_eq!(entries[0]["link"], "http://arxiv.org/abs/1");
    assert_eq!(entries[0]["authors"], json!(["Ada L", "Bob K"]));
    assert_eq!(entries[0]["categories"], json!(["cs.LG"]));
    let vtt = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000 align:start\nhello <c>there</c>\n\n00:00:02.000 --> 00:00:03.000\nhello there\n\n00:00:03.000 --> 00:00:04.000\nhello there friend\n";
    let cues = extract::vtt_cues(vtt);
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0]["text"], "hello there friend");
    assert_eq!(cues[0]["start"], "00:00:01.000");
    assert_eq!(cues[0]["end"], "00:00:04.000");
}

// ---- shaping and rendering ----

fn items(n: usize) -> Vec<Map<String, Value>> {
    (0..n)
        .map(|i| {
            let mut m = Map::new();
            m.insert("title".into(), json!(format!("Item {i}")));
            m.insert("score".into(), json!(i));
            m.insert("body".into(), json!("line one\nline, \"two\""));
            m
        })
        .collect()
}

fn request(args: Value) -> Request {
    let mut call = json!({"command": "demo.list"});
    for (k, v) in args.as_object().unwrap() {
        call[k] = v.clone();
    }
    Request::parse(&call).unwrap()
}

#[test]
fn limit_fields_and_the_default_limit_shape_the_data() {
    let a = demo();
    let s = shape(&a, &request(json!({})), items(4)).unwrap();
    assert_eq!(
        (s.count, s.truncated),
        (2, true),
        "the adapter's default limit"
    );
    let s = shape(
        &a,
        &request(json!({"limit": 50, "fields": ["title"]})),
        items(4),
    )
    .unwrap();
    assert_eq!(
        (s.count, s.truncated),
        (4, false),
        "capped at the adapter's max, all fit"
    );
    assert_eq!(s.data[0], json!({"title": "Item 0"}));
    let err = shape(&a, &request(json!({"fields": ["nope"]})), items(1))
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::InvalidArgs);
}

#[test]
fn the_request_is_checked() {
    for (args, says) in [
        (json!({}), "needs `command`"),
        (json!({"command": "x.y", "limit": 0}), "from 1 to 100"),
        (json!({"command": "x.y", "limit": 101}), "from 1 to 100"),
        (
            json!({"command": "x.y", "format": "xml"}),
            "json, markdown or csv",
        ),
        (
            json!({"command": "x.y", "fields": "title"}),
            "list of names",
        ),
        (json!({"command": "x.y", "url": "x"}), "no parameter `url`"),
    ] {
        let why = Request::parse(&args).unwrap_err();
        assert!(why.contains(says), "{args}: {why}");
    }
}

#[test]
fn the_size_cap_cuts_items_and_says_so() {
    let mut a = demo();
    a.max_limit = 100;
    let big: Vec<Map<String, Value>> = (0..100)
        .map(|i| {
            let mut m = Map::new();
            m.insert("title".into(), json!(format!("{i}")));
            m.insert("body".into(), json!("x".repeat(1_000)));
            m
        })
        .collect();
    let s = shape(&a, &request(json!({"limit": 100})), big).unwrap();
    assert!(s.truncated);
    assert!(s.count < 100 && s.count > 10, "{}", s.count);
    assert!(s.data.to_string().len() <= MAX_DATA_BYTES);
}

#[test]
fn csv_escapes_quotes_line_breaks_and_formulas() {
    assert_eq!(render::csv_field("plain"), "plain");
    assert_eq!(render::csv_field("a,b"), "\"a,b\"");
    assert_eq!(render::csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    assert_eq!(render::csv_field("two\nlines"), "\"two\nlines\"");
    assert_eq!(
        render::csv_field("=HYPERLINK(\"x\")"),
        "\"'=HYPERLINK(\"\"x\"\")\""
    );
    assert_eq!(render::csv_field("@cmd"), "'@cmd");
    let s = shape(
        &demo(),
        &request(json!({"format": "csv", "fields": ["title", "score", "body"]})),
        items(1),
    )
    .unwrap();
    assert_eq!(
        s.data,
        json!("title,score,body\r\nItem 0,0,\"line one\nline, \"\"two\"\"\"\r\n")
    );
}

#[test]
fn markdown_keeps_one_row_per_item_and_escapes_pipes_and_tags() {
    let mut list = items(1);
    list[0].insert("title".into(), json!("a | b <script>"));
    let s = shape(
        &demo(),
        &request(json!({"format": "markdown", "fields": ["title", "body"]})),
        list,
    )
    .unwrap();
    let text = s.data.as_str().unwrap();
    assert_eq!(text.lines().count(), 3, "{text}");
    assert!(text.contains("a \\| b &lt;script&gt;"), "{text}");
    assert!(text.contains("line one line, \"two\""), "{text}");
}

#[test]
fn the_envelope_has_one_shape_for_success_and_failure() {
    let a = demo();
    let s = shape(&a, &request(json!({})), items(1)).unwrap();
    let ok = ok_envelope(
        &a,
        &s,
        &Meta {
            channel: ChannelKind::Public,
            url: "https://api.demo.example/search?q=x&token=abc".into(),
            elapsed_ms: 12,
        },
    );
    for key in [
        "ok", "command", "adapter", "channel", "data", "meta", "error",
    ] {
        assert!(ok.get(key).is_some(), "{key}");
    }
    assert_eq!(ok["ok"], true);
    assert_eq!(ok["adapter"]["hash"], a.hash);
    assert_eq!(ok["meta"]["tainted_origin"], "api.demo.example");
    assert!(
        !ok["meta"]["url"].as_str().unwrap().contains("abc"),
        "address secrets masked"
    );
    let err = error_envelope(
        "demo.list",
        Some(&a),
        &SiteError::new(ErrorCode::Changed, "x"),
    );
    for key in [
        "ok", "command", "adapter", "channel", "data", "meta", "error",
    ] {
        assert!(err.get(key).is_some(), "{key}");
    }
    assert_eq!(err["error"]["code"], "changed");
}

#[test]
fn check_items_needs_the_count_and_every_required_field() {
    let a = demo();
    let mut list = items(2);
    assert!(check_items(&a, &list).ok);
    list[1].remove("score");
    let report = check_items(&a, &list);
    assert!(!report.ok);
    assert_eq!(report.missing, ["score"]);
    assert!(!check_items(&a, &items(1)).ok, "min_count 2");
}

#[test]
fn the_compiled_steps_are_open_then_read() {
    let a = demo();
    let flow = compiled_flow(&a, ChannelKind::Public, "https://api.demo.example/x");
    let steps = flow["flow"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2);
    assert_eq!(
        steps[0]["command"],
        json!(["open", "https://api.demo.example/x"])
    );
    assert_eq!(steps[1]["command"], json!(["read"]));
    assert!(flow["flow"].get("kind").is_none(), "a data flow: GET only");
}

// ---- the registry ----

#[test]
fn the_registry_runs_only_adapters_whose_hash_is_in_the_manifest() {
    let manifest = json!({"adapters": {"demo.list": file_hash(DEMO)}}).to_string();
    let r = Registry::build(&[("demo/list.toml", DEMO)], &manifest);
    assert!(r.get("demo.list").is_some());
    // An edited copy no longer matches.
    let edited = DEMO.replace("Items of the demo site", "Items");
    let r = Registry::build(&[("demo/list.toml", &edited)], &manifest);
    assert!(r.get("demo.list").is_none());
    assert!(r.refused("demo.list").unwrap().reason.contains("manifest"));
    // Not in the manifest at all, in the wrong file, or broken.
    let r = Registry::build(&[("demo/list.toml", DEMO)], r#"{"adapters": {}}"#);
    assert!(r.get("demo.list").is_none());
    let r = Registry::build(&[("other/list.toml", DEMO)], &manifest);
    assert!(r
        .refused("demo.list")
        .unwrap()
        .reason
        .contains("demo/list.toml"));
    let r = Registry::build(&[("demo/list.toml", "schema = 1")], &manifest);
    assert_eq!(r.refused_all().len(), 1);
}

// ---- the bundled adapters ----

fn sites_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/mono/browser/sites")
}

fn files_under(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_under(&path, ext, out);
        } else if path.extension().is_some_and(|e| e == ext) {
            out.push(path);
        }
    }
}

#[test]
fn every_adapter_file_is_bundled_and_its_hash_is_in_the_manifest() {
    let root = sites_dir().join("adapters");
    let mut on_disk = Vec::new();
    files_under(&root, "toml", &mut on_disk);
    let mut on_disk: Vec<String> = on_disk
        .iter()
        .map(|p| {
            p.strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    on_disk.sort();
    let mut listed: Vec<String> = bundled::FILES
        .iter()
        .map(|(p, _)| (*p).to_owned())
        .collect();
    listed.sort();
    assert_eq!(
        listed, on_disk,
        "sites/bundled.rs lists every file in sites/adapters/"
    );
    let load_errors: Vec<String> = bundled::FILES
        .iter()
        .filter_map(|(path, text)| Adapter::load(text).err().map(|e| format!("{path}: {e}")))
        .collect();
    assert!(
        load_errors.is_empty(),
        "adapters that do not load: {load_errors:#?}"
    );
    let expected: BTreeMap<String, String> = bundled::FILES
        .iter()
        .filter_map(|(_, text)| Adapter::load(text).ok().map(|a| (a.command, a.hash)))
        .collect();
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    let actual: BTreeMap<String, String> =
        serde_json::from_value(manifest["adapters"].clone()).unwrap();
    assert_eq!(
        actual,
        expected,
        "sites/manifest.json is out of date; it should be:\n{}",
        serde_json::to_string_pretty(&json!({"adapters": expected})).unwrap()
    );
    let registry = Registry::bundled();
    assert!(
        registry.refused_all().is_empty(),
        "every bundled adapter loads: {:?}",
        registry.refused_all()
    );
    assert_eq!(registry.all().count(), bundled::FILES.len());
}

/// The fixture of a bundled command: `sites/fixtures/<site>/<verb>/` holds `reply.json`,
/// `reply.xml`, `reply.vtt` or `page.txt` (the raw reply), `meta.json` (`{"channel", "url"}`) and
/// `expected.json` (the items).
#[test]
fn every_bundled_adapter_extracts_its_fixture_and_passes_its_check() {
    let registry = Registry::bundled();
    let mut problems = Vec::new();
    for adapter in registry.all() {
        if let Err(why) = check_fixture(adapter) {
            problems.push(format!("{}: {why}", adapter.command));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

fn check_fixture(adapter: &Adapter) -> Result<(), String> {
    let dir = sites_dir()
        .join("fixtures")
        .join(adapter.command.replacen('.', "/", 1));
    let read = |name: &str| {
        std::fs::read_to_string(dir.join(name))
            .map_err(|_| format!("no {name} in {}", dir.display()))
    };
    let meta: Value = serde_json::from_str(&read("meta.json")?).map_err(|e| e.to_string())?;
    let channel = match meta["channel"].as_str() {
        Some("browser") => ChannelKind::Browser,
        _ => ChannelKind::Public,
    };
    let body = ["reply.json", "reply.xml", "reply.vtt", "page.txt"]
        .iter()
        .find_map(|f| read(f).ok())
        .ok_or("no reply file")?;
    let r = Raw {
        status: 200,
        body,
        url: meta["url"].as_str().ok_or("meta has no url")?.to_owned(),
        retry_after_s: None,
    };
    if !adapter.allows(&r.url) {
        return Err("fixture url is not on its origins".into());
    }
    if let Some(blocked) = detect(adapter, &r) {
        return Err(format!("its own fixture is detected as {:?}", blocked.code));
    }
    let items = extract_items(adapter, channel, &r).map_err(|e| format!("{e:?}"))?;
    let expected: Value =
        serde_json::from_str(&read("expected.json")?).map_err(|e| e.to_string())?;
    let got = Value::Array(items.iter().cloned().map(Value::Object).collect());
    if got != expected {
        return Err(format!(
            "extracted items differ; got:\n{}",
            serde_json::to_string_pretty(&got).unwrap_or_default()
        ));
    }
    let report = check_items(adapter, &items);
    if !report.ok {
        return Err(format!("its [check] fails on its fixture: {report:?}"));
    }
    Ok(())
}

/// Browser adapters: `waf.txt` (a consent or bot-check page) must answer `waf`, `login.txt` (the
/// signed-out wall) must answer `login_required` for every read that needs a login, a page that
/// is none of the expected ones is `changed`, and a login read ships off.
#[test]
fn browser_adapters_name_consent_and_login_pages_and_a_generic_page_is_changed() {
    let registry = Registry::bundled();
    let mut problems = Vec::new();
    let mut seen = 0;
    for adapter in registry.all() {
        if adapter.channels.contains(&ChannelKind::Browser) {
            seen += 1;
            if let Err(why) = check_blocks(adapter) {
                problems.push(format!("{}: {why}", adapter.command));
            }
        }
    }
    assert!(seen > 0);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn check_blocks(adapter: &Adapter) -> Result<(), String> {
    let dir = sites_dir()
        .join("fixtures")
        .join(adapter.command.replacen('.', "/", 1));
    let page = |body: String| Raw {
        status: 200,
        body,
        url: format!("https://{}/", adapter.origins[0]),
        retry_after_s: None,
    };
    let read = |name: &str| {
        std::fs::read_to_string(dir.join(name)).map_err(|_| format!("no {name} fixture"))
    };
    // A consent or bot-check page is `waf` (every login read must say how, others when they can).
    if adapter.login != Login::None && adapter.detect.waf.is_none() {
        return Err("a login read has no [detect] waf".into());
    }
    if adapter.detect.waf.is_some() {
        let code = detect(adapter, &page(read("waf.txt")?)).map(|e| e.code);
        if code != Some(ErrorCode::Waf) {
            return Err(format!("waf.txt answers {code:?}, not waf"));
        }
    }
    if adapter.login != Login::None {
        let code = detect(adapter, &page(read("login.txt")?)).map(|e| e.code);
        if code != Some(ErrorCode::LoginRequired) {
            return Err(format!("login.txt answers {code:?}, not login_required"));
        }
        if adapter.default_on {
            return Err("a login read must ship off".into());
        }
        if adapter.channels != [ChannelKind::Browser] {
            return Err("a login read is browser only".into());
        }
        let none = SiteRules::default();
        if none.adapter_on(&none, &adapter.command) {
            return Err("a login read is on when nobody chose".into());
        }
    }
    let generic = page(
        "- main\n  - heading \"A redesigned page\" [level=1]\n  - link \"Home\" [ref=e1]".into(),
    );
    match extract_items(adapter, ChannelKind::Browser, &generic) {
        Err(e) if e.code == ErrorCode::Changed => Ok(()),
        other => Err(format!("a generic page answers {other:?}, not changed")),
    }
}
