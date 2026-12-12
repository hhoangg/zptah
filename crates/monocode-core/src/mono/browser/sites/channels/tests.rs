//! The public channels with a fake HTTP client and fake local tools: redirects, the anonymous
//! GitHub read, the pinned yt-dlp and what each tool is run with. Nothing reaches the network.
use super::*;
use crate::mono::browser::sites::{Adapter, Registry};
use std::collections::HashMap;
use std::sync::Mutex;

fn adapter(command: &str) -> Adapter {
    Registry::bundled()
        .get(command)
        .unwrap_or_else(|| panic!("{command} is bundled"))
        .clone()
}

/// Answers GETs from a table of address to reply and records the addresses asked for.
#[derive(Default)]
struct FakeHttp {
    replies: HashMap<String, HttpReply>,
    asked: Mutex<Vec<String>>,
}
impl FakeHttp {
    fn with(mut self, url: &str, reply: HttpReply) -> Self {
        self.replies.insert(url.to_owned(), reply);
        self
    }
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}
impl Http for FakeHttp {
    fn get(&self, url: &str, _accept: &str, _deadline: Instant) -> Result<HttpReply, SiteError> {
        self.asked.lock().unwrap().push(url.to_owned());
        self.replies.get(url).cloned().ok_or_else(|| {
            SiteError::new(ErrorCode::Unavailable, format!("no fake reply for {url}"))
        })
    }
}

fn ok(body: &str) -> HttpReply {
    HttpReply {
        status: 200,
        body: body.into(),
        ..HttpReply::default()
    }
}

fn moved(to: &str) -> HttpReply {
    HttpReply {
        status: 302,
        location: Some(to.into()),
        ..HttpReply::default()
    }
}

const TOP: &str = "https://hn.algolia.com/api/v1/search?tags=front_page&hitsPerPage=20";

#[test]
fn a_redirect_is_followed_only_to_the_adapters_own_https_hosts() {
    let hn = adapter("hn.top");
    let http = FakeHttp::default()
        .with(TOP, moved("/api/v1/search?page=0"))
        .with(
            "https://hn.algolia.com/api/v1/search?page=0",
            ok("{\"hits\": []}"),
        );
    let raw = http_read(&http, &hn, TOP, "application/json").unwrap();
    assert_eq!(raw.url, "https://hn.algolia.com/api/v1/search?page=0");
    assert_eq!(raw.body, "{\"hits\": []}");
    for target in [
        "https://evil.example/steal",
        "http://hn.algolia.com/api/v1/search",
        "https://user:pw@hn.algolia.com/",
        "https://hn.algolia.com:8443/",
        "https://169.254.169.254/latest/meta-data",
        "file:///etc/passwd",
    ] {
        let http = FakeHttp::default().with(TOP, moved(target));
        let err = http_read(&http, &hn, TOP, "application/json").unwrap_err();
        assert_eq!(err.code, ErrorCode::Refused, "{target}");
        assert_eq!(http.asked(), [TOP], "{target} was never requested");
    }
}

#[test]
fn too_many_redirects_and_an_address_off_the_origins_are_not_fetched() {
    let hn = adapter("hn.top");
    let http = FakeHttp::default().with(TOP, moved(TOP));
    let err = http_read(&http, &hn, TOP, "application/json").unwrap_err();
    assert_eq!(err.code, ErrorCode::Unavailable);
    assert_eq!(http.asked().len(), MAX_REDIRECTS + 1);
    let http = FakeHttp::default();
    let err = http_read(
        &http,
        &hn,
        "https://news.ycombinator.com/",
        "application/json",
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Refused);
    assert!(http.asked().is_empty());
}

#[test]
fn statuses_and_retry_after_are_passed_on() {
    let hn = adapter("hn.top");
    let http = FakeHttp::default().with(
        TOP,
        HttpReply {
            status: 429,
            retry_after_s: Some(120),
            ..HttpReply::default()
        },
    );
    let raw = http_read(&http, &hn, TOP, "application/json").unwrap();
    assert_eq!((raw.status, raw.retry_after_s), (429, Some(120)));
}

// ---- local tools ----

type Script = Box<dyn Fn(&str, &[String], &Path) -> ToolOutput + Send + Sync>;
/// One recorded run: the tool's name, its arguments and its environment.
type Run = (String, Vec<String>, Vec<(String, String)>);

/// Finds the tools it was given and answers each run with a script; records every run.
struct FakeTools {
    installed: Vec<&'static str>,
    script: Script,
    runs: Mutex<Vec<Run>>,
}
impl FakeTools {
    fn new(installed: Vec<&'static str>, script: Script) -> Arc<Self> {
        Arc::new(Self {
            installed,
            script,
            runs: Mutex::new(Vec::new()),
        })
    }
    fn runs(&self) -> Vec<Run> {
        self.runs.lock().unwrap().clone()
    }
}
impl Tools for FakeTools {
    fn find(&self, name: &str) -> Option<PathBuf> {
        self.installed
            .contains(&name)
            .then(|| PathBuf::from(format!("/fake/bin/{name}")))
    }
    fn run(
        &self,
        program: &Path,
        args: &[String],
        dir: &Path,
        env: &[(&str, String)],
        _timeout: Duration,
    ) -> Result<ToolOutput, SiteError> {
        let name = program.file_name().unwrap().to_string_lossy().into_owned();
        self.runs.lock().unwrap().push((
            name.clone(),
            args.to_vec(),
            env.iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        ));
        Ok((self.script)(&name, args, dir))
    }
}

fn out(code: i32, stdout: &str, stderr: &str) -> ToolOutput {
    ToolOutput {
        code: Some(code),
        stdout: stdout.into(),
        stderr: stderr.into(),
    }
}

fn channels(http: FakeHttp, tools: Arc<FakeTools>) -> Channels {
    Channels {
        http: Arc::new(http),
        tools,
    }
}

const ISSUE: &str = "https://api.github.com/repos/demo-org/parser/issues/42";

fn issue_call() -> PublicCall {
    PublicCall::Github {
        path: "repos/demo-org/parser/issues/42".into(),
        url: ISSUE.into(),
    }
}

/// A fake that fails the test when the GitHub channel starts any local tool.
fn no_tools() -> Arc<FakeTools> {
    FakeTools::new(
        vec!["gh"],
        Box::new(|name, _, _| panic!("the public GitHub channel started {name}")),
    )
}

#[test]
fn github_is_read_anonymously_over_http_and_never_starts_gh() {
    let tools = no_tools();
    let http = Arc::new(FakeHttp::default().with(ISSUE, ok("{\"number\": 42}")));
    let c = Channels {
        http: http.clone(),
        tools: tools.clone(),
    };
    let raw = c.fetch(&adapter("github.issue"), &issue_call()).unwrap();
    assert_eq!(raw.body, "{\"number\": 42}");
    assert_eq!(raw.url, ISSUE);
    assert_eq!(http.asked(), [ISSUE]);
    assert!(tools.runs().is_empty(), "no process, so no gh login");
}

#[test]
fn github_sends_no_credential_and_ignores_the_users_gh_config_and_tokens() {
    // `Http::get(url, accept, deadline)` is the whole request surface: no header or token
    // parameter exists, and `UreqHttp` has no cookie store, so nothing can carry a credential.
    struct Spy(Mutex<Vec<(String, String)>>);
    impl Http for Spy {
        fn get(&self, url: &str, accept: &str, _d: Instant) -> Result<HttpReply, SiteError> {
            self.0.lock().unwrap().push((url.into(), accept.into()));
            Ok(ok("{}"))
        }
    }
    let spy = Arc::new(Spy(Mutex::new(Vec::new())));
    let c = Channels {
        http: spy.clone(),
        tools: no_tools(),
    };
    c.fetch(&adapter("github.issue"), &issue_call()).unwrap();
    let sent = spy.0.lock().unwrap().clone();
    assert_eq!(
        sent,
        [(ISSUE.to_owned(), "application/vnd.github+json".to_owned())]
    );
    // The source of the channel never names the variables that carry a login.
    let source = include_str!("../channels.rs");
    let code = source.split("#[cfg(test)]").next().unwrap();
    for needle in [
        "GH_CONFIG_DIR",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "\"gh\"",
    ] {
        assert!(
            !code.contains(needle),
            "{needle} must not appear in channels.rs"
        );
    }
}

#[test]
fn github_refuses_a_private_resource_and_keeps_a_plain_not_found() {
    let adapter_ = adapter("github.repo");
    let repo = "https://api.github.com/repos/demo-org/secret";
    let call = PublicCall::Github {
        path: "repos/demo-org/secret".into(),
        url: repo.into(),
    };
    let reply = |status: u16, body: &str| HttpReply {
        status,
        body: body.into(),
        ..HttpReply::default()
    };
    for (status, body) in [
        (
            200,
            "{\"private\": true, \"full_name\": \"demo-org/secret\"}",
        ),
        (200, "{\"base\": {\"repo\": {\"private\": true}}}"),
        (200, "{\"repository\": {\"private\": true}}"),
        (401, "{\"message\": \"Bad credentials\"}"),
    ] {
        let c = channels(
            FakeHttp::default().with(repo, reply(status, body)),
            no_tools(),
        );
        let err = c.fetch(&adapter_, &call).unwrap_err();
        assert_eq!(err.code, ErrorCode::Refused, "{status} {body}");
    }
    // Without a login a private repository is a 404: no data, reported as the status.
    let c = channels(
        FakeHttp::default().with(repo, reply(404, "{\"message\": \"Not Found\"}")),
        no_tools(),
    );
    assert_eq!(c.fetch(&adapter_, &call).unwrap().status, 404);
    // A public repository passes.
    let c = channels(
        FakeHttp::default().with(repo, reply(200, "{\"private\": false}")),
        no_tools(),
    );
    assert_eq!(c.fetch(&adapter_, &call).unwrap().status, 200);
}

const VIDEO: &str = "https://www.youtube.com/watch?v=aBcDeFgHiJk";

fn video_call(transcript: bool) -> PublicCall {
    PublicCall::Ytdlp {
        video: VIDEO.into(),
        transcript,
        lang: "en".into(),
    }
}

#[test]
fn ytdlp_must_be_installed_and_exactly_the_pinned_version() {
    let tools = FakeTools::new(vec![], Box::new(|_, _, _| out(0, "", "")));
    let c = channels(FakeHttp::default(), tools.clone());
    let err = c
        .fetch(&adapter("youtube.video"), &video_call(false))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Unavailable);
    assert!(
        err.message.contains(YTDLP_VERSION) && err.message.contains("does not install"),
        "{}",
        err.message
    );
    assert!(
        tools.runs().is_empty(),
        "nothing ran, nothing was installed"
    );
    let tools = FakeTools::new(
        vec!["yt-dlp"],
        Box::new(|_, args, _| {
            if args == ["--version"] {
                out(0, "2025.01.01\n", "")
            } else {
                out(0, "{}", "")
            }
        }),
    );
    let c = channels(FakeHttp::default(), tools.clone());
    let err = c
        .fetch(&adapter("youtube.video"), &video_call(false))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Unavailable);
    assert!(err.message.contains("2025.01.01"), "{}", err.message);
    assert_eq!(tools.runs().len(), 1, "only --version ran");
}

fn pinned(rest: impl Fn(&[String], &Path) -> ToolOutput + Send + Sync + 'static) -> Arc<FakeTools> {
    FakeTools::new(
        vec!["yt-dlp"],
        Box::new(move |_, args, dir| {
            if args == ["--version"] {
                out(0, &format!("{YTDLP_VERSION}\n"), "")
            } else {
                rest(args, dir)
            }
        }),
    )
}

#[test]
fn ytdlp_metadata_never_downloads_ignores_config_and_puts_the_address_last() {
    let tools = pinned(|_, _| out(0, "{\"id\": \"aBcDeFgHiJk\"}", ""));
    let c = channels(FakeHttp::default(), tools.clone());
    let raw = c
        .fetch(&adapter("youtube.video"), &video_call(false))
        .unwrap();
    assert_eq!(raw.body, "{\"id\": \"aBcDeFgHiJk\"}");
    let runs = tools.runs();
    let args = &runs[1].1;
    for flag in [
        "--ignore-config",
        "--skip-download",
        "--no-playlist",
        "--dump-json",
        "--no-exec",
    ] {
        assert!(args.iter().any(|a| a == flag), "{flag}: {args:?}");
    }
    assert_eq!(&args[args.len() - 2..], ["--", VIDEO]);
    let env: HashMap<String, String> = runs[1].2.iter().cloned().collect();
    assert_eq!(
        env.get("HOME"),
        env.get("XDG_CONFIG_HOME"),
        "a fresh home, no user config"
    );
    for key in env.keys() {
        assert!(
            matches!(
                key.as_str(),
                "PATH"
                    | "LANG"
                    | "HOME"
                    | "TMPDIR"
                    | "XDG_CONFIG_HOME"
                    | "XDG_CACHE_HOME"
                    | "SYSTEMROOT"
                    | "WINDIR"
                    | "PATHEXT"
                    | "COMSPEC"
                    | "USERPROFILE"
                    | "TEMP"
                    | "TMP"
            ),
            "{key}"
        );
    }
}

#[test]
fn ytdlp_subtitles_are_read_from_its_own_folder_and_errors_are_named() {
    let tools = pinned(|args, dir| {
        assert!(args.iter().any(|a| a == "--write-auto-subs"), "{args:?}");
        assert!(
            args.windows(2)
                .any(|w| w[0] == "--sub-langs" && w[1] == "en"),
            "{args:?}"
        );
        std::fs::write(
            dir.join("subs.en.vtt"),
            "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nhi\n",
        )
        .unwrap();
        out(0, "", "")
    });
    let c = channels(FakeHttp::default(), tools);
    let raw = c
        .fetch(&adapter("youtube.transcript"), &video_call(true))
        .unwrap();
    assert!(raw.body.contains("hi"));
    let tools = pinned(|_, _| out(0, "", ""));
    let c = channels(FakeHttp::default(), tools);
    let err = c
        .fetch(&adapter("youtube.transcript"), &video_call(true))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    for (stderr, code) in [
        ("ERROR: [youtube] x: Video unavailable", ErrorCode::NotFound),
        (
            "ERROR: HTTP Error 429: Too Many Requests",
            ErrorCode::RateLimited,
        ),
        (
            "ERROR: Sign in to confirm you're not a bot",
            ErrorCode::LoginRequired,
        ),
        ("ERROR: something else", ErrorCode::Unavailable),
    ] {
        let tools = pinned(move |_, _| out(1, "", stderr));
        let c = channels(FakeHttp::default(), tools);
        assert_eq!(
            c.fetch(&adapter("youtube.video"), &video_call(false))
                .unwrap_err()
                .code,
            code,
            "{stderr}"
        );
    }
}

#[test]
fn the_pinned_version_compares_by_number() {
    assert!(ytdlp_version_ok(YTDLP_VERSION));
    let unpadded: String = YTDLP_VERSION
        .split('.')
        .map(|p| p.trim_start_matches('0'))
        .collect::<Vec<_>>()
        .join(".");
    assert!(ytdlp_version_ok(&unpadded));
    assert!(!ytdlp_version_ok("2099.01.01"));
    assert!(!ytdlp_version_ok("nightly"));
    assert!(!ytdlp_version_ok(""));
}

#[test]
fn tools_run_with_a_minimal_environment() {
    let home = Path::new("/tmp/zp-home");
    let env = tool_env(home);
    let keys: Vec<&str> = env.iter().map(|(k, _)| *k).collect();
    for key in ["PATH", "HOME", "LANG"] {
        assert!(keys.contains(&key), "{key}");
    }
    for (k, v) in &env {
        if !matches!(
            *k,
            "PATH" | "LANG" | "SYSTEMROOT" | "WINDIR" | "PATHEXT" | "COMSPEC"
        ) {
            assert_eq!(v, "/tmp/zp-home", "{k}");
        }
    }
}
