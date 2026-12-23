//! The public channels of `site_read`: reads that need no browser and no credentials.
//!
//! * `http`: one GET over https to a host the adapter lists. Redirects are not followed by the
//!   client: each one is checked against the adapter's origins (https only) and followed by hand,
//!   at most [`MAX_REDIRECTS`] times. Bounded by [`HTTP_TIMEOUT`] and [`MAX_BODY`]. No cookie,
//!   no token and no header of the user's is ever sent.
//! * `github`: the anonymous REST API at `https://api.github.com/<path>`, over the same HTTP
//!   client. It never uses `gh` or any login of the user's, so a private repository is never
//!   readable: a 401 or a body that says `"private": true` is refused.
//! * `ytdlp`: `yt-dlp` of exactly [`YTDLP_VERSION`], metadata (`--dump-json`) or subtitles, never a
//!   download. zptah never installs it: when it is missing or another version, the read is
//!   `unavailable` and says how to install the pinned one. It runs with `--ignore-config`, an
//!   empty environment and a fresh temporary folder as its home and working directory.
use super::{Adapter, ErrorCode, Fetcher, PublicCall, Raw, SiteError};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The whole time one HTTP read may take (connect, redirects and body).
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The most bytes of a reply that are read; a larger one is cut and reported as changed.
pub const MAX_BODY: usize = 10 * 1024 * 1024;
pub const MAX_REDIRECTS: usize = 3;
/// The most time `yt-dlp` may run.
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(30);
/// The yt-dlp version zptah runs, and only this one.
pub const YTDLP_VERSION: &str = "2026.08.19";
const USER_AGENT: &str = "zptah-site-read/1";

// ---- HTTP ----

/// One HTTP reply, redirects not followed.
#[derive(Clone, Debug, Default)]
pub struct HttpReply {
    pub status: u16,
    pub location: Option<String>,
    pub retry_after_s: Option<u64>,
    pub body: String,
}

/// Sends one GET. The real one is [`UreqHttp`]; tests answer from a table.
pub trait Http: Send + Sync {
    fn get(&self, url: &str, accept: &str, deadline: Instant) -> Result<HttpReply, SiteError>;
}

/// GETs `url` for `adapter`, following at most [`MAX_REDIRECTS`] redirects, each to an https
/// address on the adapter's origins.
pub fn http_read(
    http: &dyn Http,
    adapter: &Adapter,
    url: &str,
    accept: &str,
) -> Result<Raw, SiteError> {
    let deadline = Instant::now() + HTTP_TIMEOUT;
    let mut current = url.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        if !adapter.allows(&current) {
            return Err(SiteError::new(
                ErrorCode::Refused,
                "The site redirected to an address that is not one of this adapter's sites, so it was not followed.",
            ));
        }
        let reply = http.get(&current, accept, deadline)?;
        if (300..400).contains(&reply.status) {
            let Some(location) = reply.location.filter(|l| !l.trim().is_empty()) else {
                return Err(SiteError::new(
                    ErrorCode::Unavailable,
                    format!("The site answered {} with no address.", reply.status),
                ));
            };
            current = url::Url::parse(&current)
                .and_then(|base| base.join(location.trim()))
                .map(|u| u.to_string())
                .map_err(|_| {
                    SiteError::new(ErrorCode::Unavailable, "A redirect address did not parse.")
                })?;
            continue;
        }
        return Ok(Raw {
            status: reply.status,
            body: reply.body,
            url: current,
            retry_after_s: reply.retry_after_s,
        });
    }
    Err(SiteError::new(
        ErrorCode::Unavailable,
        format!("The site redirected more than {MAX_REDIRECTS} times."),
    ))
}

/// The real HTTP client: rustls, no redirects, no cookies, bounded time and size.
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self {
            agent: ureq::AgentBuilder::new()
                .redirects(0)
                .timeout_connect(CONNECT_TIMEOUT)
                .timeout(HTTP_TIMEOUT)
                .user_agent(USER_AGENT)
                .build(),
        }
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str, accept: &str, deadline: Instant) -> Result<HttpReply, SiteError> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(SiteError::new(
                ErrorCode::Timeout,
                "The site did not answer in time.",
            ));
        }
        let response = match self
            .agent
            .get(url)
            .timeout(left)
            .set("Accept", accept)
            .call()
        {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(t)) => {
                let text = t.to_string().to_lowercase();
                let code = if text.contains("timed out") || text.contains("timeout") {
                    ErrorCode::Timeout
                } else {
                    ErrorCode::Unavailable
                };
                return Err(SiteError::new(
                    code,
                    "The site could not be reached (network, DNS or TLS).",
                ));
            }
        };
        let status = response.status();
        let location = response.header("Location").map(str::to_owned);
        let retry_after_s = response
            .header("Retry-After")
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|s| s.min(3_600));
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(MAX_BODY as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| SiteError::new(ErrorCode::Timeout, "The reply was cut off."))?;
        if bytes.len() > MAX_BODY {
            return Err(SiteError::new(
                ErrorCode::Changed,
                "The reply is larger than zptah reads (10 MB).",
            ));
        }
        Ok(HttpReply {
            status,
            location,
            retry_after_s,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        })
    }
}

// ---- local tools ----

/// What a local tool printed.
#[derive(Clone, Debug, Default)]
pub struct ToolOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs a local tool (`yt-dlp`). The real one is [`ProcessTools`]; tests fake it.
pub trait Tools: Send + Sync {
    /// The path of a tool, if it is installed.
    fn find(&self, name: &str) -> Option<PathBuf>;
    /// Runs `program args` in `dir` with only `env`, for at most `timeout`, keeping at most
    /// [`MAX_BODY`] bytes of output.
    fn run(
        &self,
        program: &Path,
        args: &[String],
        dir: &Path,
        env: &[(&str, String)],
        timeout: Duration,
    ) -> Result<ToolOutput, SiteError>;
}

/// The real tools: found on the login-shell PATH a Finder-launched app sees.
pub struct ProcessTools;

fn read_capped(mut from: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = (&mut from).take(MAX_BODY as u64).read_to_end(&mut out);
        // Drain the rest so the child never blocks on a full pipe.
        let _ = std::io::copy(&mut from, &mut std::io::sink());
        out
    })
}

impl Tools for ProcessTools {
    fn find(&self, name: &str) -> Option<PathBuf> {
        crate::scm::resolve_gui_binary(name)
    }
    fn run(
        &self,
        program: &Path,
        args: &[String],
        dir: &Path,
        env: &[(&str, String)],
        timeout: Duration,
    ) -> Result<ToolOutput, SiteError> {
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(dir)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in env {
            command.env(k, v);
        }
        crate::process::configure_child(&mut command);
        let mut child = command.spawn().map_err(|_| {
            SiteError::new(ErrorCode::Unavailable, "The tool could not be started.")
        })?;
        let out = read_capped(child.stdout.take().expect("piped"));
        let err = read_capped(child.stderr.take().expect("piped"));
        let started = Instant::now();
        let code = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) if started.elapsed() >= timeout => {
                    crate::process::terminate(&mut child);
                    let _ = child.wait();
                    return Err(SiteError::new(
                        ErrorCode::Timeout,
                        "The tool did not finish in time.",
                    ));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(_) => break None,
            }
        };
        Ok(ToolOutput {
            code,
            stdout: String::from_utf8_lossy(&out.join().unwrap_or_default()).into_owned(),
            stderr: String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned(),
        })
    }
}

/// The variables a tool runs with: `PATH` (to find its interpreter), a locale, `HOME` and the
/// temporary folders set to `home`. Nothing of the user's environment, so no token, proxy or
/// config reaches it.
fn tool_env(home: &Path) -> Vec<(&'static str, String)> {
    let home = home.to_string_lossy().into_owned();
    // Windows adds its system variables below.
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut env = vec![
        ("PATH", std::env::var("PATH").unwrap_or_default()),
        ("LANG", "C.UTF-8".to_owned()),
        ("HOME", home.clone()),
        ("TMPDIR", home.clone()),
        ("XDG_CONFIG_HOME", home.clone()),
        ("XDG_CACHE_HOME", home.clone()),
    ];
    #[cfg(windows)]
    for key in ["SYSTEMROOT", "WINDIR", "PATHEXT", "COMSPEC"] {
        if let Ok(v) = std::env::var(key) {
            env.push((key, v));
        }
    }
    #[cfg(windows)]
    {
        env.push(("USERPROFILE", home.clone()));
        env.push(("TEMP", home.clone()));
        env.push(("TMP", home));
    }
    env
}

/// Whether a `yt-dlp --version` line is [`YTDLP_VERSION`] (`2026.08.19` and `2026.8.19` are the
/// same version).
pub fn ytdlp_version_ok(printed: &str) -> bool {
    let parts =
        |s: &str| -> Option<Vec<u64>> { s.trim().split('.').map(|p| p.parse().ok()).collect() };
    match (parts(printed), parts(YTDLP_VERSION)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn ytdlp_install_hint() -> String {
    format!("Ask the user to install yt-dlp {YTDLP_VERSION} themselves (for example `pipx install yt-dlp=={YTDLP_VERSION}`); zptah does not install it.")
}

// ---- the fetcher ----

/// The public channels: HTTP (also GitHub's anonymous API) and `yt-dlp`.
pub struct Channels {
    pub http: Arc<dyn Http>,
    pub tools: Arc<dyn Tools>,
}

impl Default for Channels {
    fn default() -> Self {
        Self {
            http: Arc::new(UreqHttp::default()),
            tools: Arc::new(ProcessTools),
        }
    }
}

fn accept_of(adapter: &Adapter) -> &'static str {
    match adapter.public.as_ref().map(|p| p.format) {
        Some(super::BodyFormat::Atom) => "application/atom+xml, application/xml;q=0.9",
        _ => "application/json",
    }
}

impl Channels {
    /// GitHub's anonymous REST API. The public channel never carries a credential: the request
    /// goes through the plain HTTP client (no cookie, token or `gh` login), so only what GitHub
    /// serves to anyone is read. A private repository answers 404 (not found) without a login;
    /// should a 401 or a `"private": true` body ever arrive, nothing is returned.
    fn github(&self, adapter: &Adapter, url: &str) -> Result<Raw, SiteError> {
        let raw = http_read(
            self.http.as_ref(),
            adapter,
            url,
            "application/vnd.github+json",
        )?;
        if github_is_private(&raw) {
            return Err(SiteError::new(
                ErrorCode::Refused,
                "This is a private GitHub resource. The public channel reads only public data, so nothing was read.",
            ));
        }
        Ok(raw)
    }

    fn ytdlp(&self, video: &str, transcript: bool, lang: &str) -> Result<Raw, SiteError> {
        let Some(program) = self.tools.find("yt-dlp") else {
            return Err(SiteError::new(
                ErrorCode::Unavailable,
                format!("yt-dlp is not installed. {}", ytdlp_install_hint()),
            ));
        };
        let home = tempfile::tempdir()
            .map_err(|_| SiteError::new(ErrorCode::Unavailable, "No temporary folder."))?;
        let env = tool_env(home.path());
        let version = self.tools.run(
            &program,
            &["--version".to_owned()],
            home.path(),
            &env,
            Duration::from_secs(10),
        )?;
        let printed = version
            .stdout
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_owned();
        if version.code != Some(0) || !ytdlp_version_ok(&printed) {
            let shown: String = printed
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
                .take(20)
                .collect();
            return Err(SiteError::new(
                ErrorCode::Unavailable,
                format!(
                    "zptah runs only yt-dlp {YTDLP_VERSION}, and this one is {}. {}",
                    if shown.is_empty() {
                        "unknown".to_owned()
                    } else {
                        shown
                    },
                    ytdlp_install_hint()
                ),
            ));
        }
        let mut args: Vec<String> = [
            "--ignore-config",
            "--no-cache-dir",
            "--no-playlist",
            "--no-warnings",
            "--skip-download",
            "--no-exec",
            "--socket-timeout",
            "10",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        if transcript {
            args.extend(
                [
                    "--write-subs",
                    "--write-auto-subs",
                    "--sub-format",
                    "vtt",
                    "--sub-langs",
                    lang,
                    "-P",
                    &home.path().to_string_lossy(),
                    "-o",
                    "subs.%(ext)s",
                ]
                .iter()
                .map(|s| (*s).to_owned()),
            );
        } else {
            args.push("--dump-json".into());
        }
        args.push("--".into());
        args.push(video.to_owned());
        let out = self
            .tools
            .run(&program, &args, home.path(), &env, TOOL_TIMEOUT)?;
        if out.code != Some(0) {
            let err = out.stderr.to_lowercase();
            let (code, message) =
                if err.contains("http error 429") || err.contains("too many requests") {
                    (ErrorCode::RateLimited, "YouTube is rate limiting reads.")
                } else if err.contains("sign in to confirm") || err.contains("login required") {
                    (
                        ErrorCode::LoginRequired,
                        "YouTube wants a login for this video.",
                    )
                } else if err.contains("video unavailable")
                    || err.contains("private video")
                    || err.contains("not available")
                {
                    (ErrorCode::NotFound, "The video is not available.")
                } else {
                    (ErrorCode::Unavailable, "yt-dlp could not read the video.")
                };
            return Err(SiteError::new(code, message));
        }
        let body = if transcript {
            let vtt = std::fs::read_dir(home.path())
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|e| e == "vtt"))
                .ok_or_else(|| {
                    SiteError::new(
                        ErrorCode::NotFound,
                        format!("The video has no subtitles in `{lang}`."),
                    )
                })?;
            let meta = vtt.metadata().map(|m| m.len()).unwrap_or(0);
            if meta > MAX_BODY as u64 {
                return Err(SiteError::new(
                    ErrorCode::Changed,
                    "The subtitles are too large.",
                ));
            }
            std::fs::read_to_string(&vtt).map_err(|_| {
                SiteError::new(ErrorCode::Unavailable, "The subtitles could not be read.")
            })?
        } else {
            out.stdout
        };
        Ok(Raw {
            status: 200,
            body,
            url: video.to_owned(),
            retry_after_s: None,
        })
    }
}

/// Whether a GitHub reply is about something private: a 401, or a JSON body with
/// `"private": true` (a repository, or the repository of an issue or pull request).
fn github_is_private(raw: &Raw) -> bool {
    if raw.status == 401 {
        return true;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw.body) else {
        return false;
    };
    value["private"].as_bool() == Some(true)
        || value["base"]["repo"]["private"].as_bool() == Some(true)
        || value["head"]["repo"]["private"].as_bool() == Some(true)
        || value["repository"]["private"].as_bool() == Some(true)
}

impl Fetcher for Channels {
    fn fetch(&self, adapter: &Adapter, call: &PublicCall) -> Result<Raw, SiteError> {
        match call {
            PublicCall::Http { url } => {
                http_read(self.http.as_ref(), adapter, url, accept_of(adapter))
            }
            PublicCall::Github { url, .. } => self.github(adapter, url),
            PublicCall::Ytdlp {
                video,
                transcript,
                lang,
            } => self.ytdlp(video, *transcript, lang),
        }
    }
}

#[cfg(test)]
mod tests;
