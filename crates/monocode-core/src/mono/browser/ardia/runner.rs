//! Runs the `ardia` command and reads what it prints.
//!
//! [`Runner`] is the only place a process is started, so every other part of the Ardia backend
//! takes a `dyn Runner` and its tests replay recorded replies (see `fixtures/`). [`Cli`] turns the
//! three reply shapes of section 12b of the design spec into one `Result`:
//!
//! * `ardia browse --session S --json <cmd> [-- <values>]` prints `{success, data, error, code?, remedy?}`;
//! * `ardia call <method> --params J --json` prints the bare result;
//! * `ardia tabs open|close ... --json` prints `{ok, applied, results, tabs, ...}`.
//!
//! Exit codes: 0 ok, 1 refused or failed, 2 Ardia (or the browse daemon) can not be reached.
//!
//! The form of every `ardia browse` call (design spec section 12b, "Arguments"):
//! `ardia browse --session S --json <cmd> [flags] -- <values...>`. Every option is before the
//! command, every value a Mono supplied (a text, a key, an address, a ref, a path) is after a
//! `--` and is taken literally there, and nothing follows the values (not even `--json`).
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const EXIT_REFUSED: i32 = 1;
pub const EXIT_UNREACHABLE: i32 = 2;
/// The longest an `ardia browse` command may take (a big page, a slow load).
pub const BROWSE_TIMEOUT: Duration = Duration::from_secs(60);
/// The longest a quick control call (`hello`, `tabs.hold`, `tabs close`) may take.
pub const QUICK_TIMEOUT: Duration = Duration::from_secs(15);
/// The most a command may print before the call fails (a page snapshot is far below it).
pub const MAX_OUTPUT: usize = 8 * 1024 * 1024;
/// The string Ardia prints when its Control setting is off. Section 12b: not measured, the
/// fixture `call_control_off.stderr.txt` assumes it comes on stderr with exit 1.
const CONTROL_OFF: &str = "Control is off";

/// Stops one `ardia` call from another thread: the process runner polls it and kills the
/// process tree of the call. Cloning shares the flag.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);
impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// What a finished process printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Why no [`Output`] came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunFailure {
    /// There is no `ardia` command to run.
    NotFound,
    /// The process did not finish in time and was killed.
    TimedOut,
    /// It printed more than [`MAX_OUTPUT`] bytes.
    TooLarge,
    Spawn(String),
    /// The call's [`CancelToken`] fired and the process was killed.
    Cancelled,
}

/// A process whose stdout is read line by line (the event stream). Dropping it stops the process.
pub trait LineStream: Send {
    /// The next line, or `None` when the stream ended.
    fn next_line(&mut self) -> Option<String>;
    /// A handle that stops the process from another thread (the reader may be blocked).
    fn stopper(&self) -> Box<dyn Fn() + Send + Sync> {
        Box::new(|| {})
    }
}

// ---- values that reach the command line ----

/// A value a Mono supplied (a selector, a text, a key), safe to put in the `ardia` argv: the
/// command parses `-x` and `--x=y` as flags, so a value that starts with `-` is refused, as is
/// anything with a control character. M2 passes every Mono-supplied value through this.
pub fn plain_value<'a>(what: &str, value: &'a str) -> Result<&'a str, String> {
    let bad = |why: &str| Err(format!("`{what}` {why}."));
    if value.trim().is_empty() {
        return bad("is empty");
    }
    if value.starts_with('-') || value.trim_start().starts_with('-') {
        return bad("must not start with `-` (it would be read as an option)");
    }
    if value.chars().any(char::is_control) {
        return bad("must not contain control characters");
    }
    if value.len() > 2000 {
        return bad("is too long");
    }
    Ok(value)
}

/// A text a Mono supplied that goes after `--` (typed text, a key, an option): it is taken
/// literally there, so a leading `-` is fine. Only what can not travel in an argument is refused:
/// a NUL, and a text over `max` characters.
pub fn literal_value<'a>(
    what: &str,
    value: &'a str,
    allow_empty: bool,
    max: usize,
) -> Result<&'a str, String> {
    if value.is_empty() && !allow_empty {
        return Err(format!("`{what}` is empty."));
    }
    if value.contains('\0') {
        return Err(format!("`{what}` must not contain a NUL character."));
    }
    if value.chars().count() > max {
        return Err(format!("`{what}` is too long (over {max} characters)."));
    }
    Ok(value)
}

/// An address for the command line: http or https with a host, never a leading `-`.
pub fn web_url(value: &str) -> Result<String, String> {
    let url = plain_value("url", value.trim())?;
    let parsed = url::Url::parse(url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());
    match parsed {
        Some(_) => Ok(url.to_owned()),
        None => Err("Only http and https addresses can be opened (not javascript:, data:, file: or others).".into()),
    }
}

/// Starts `ardia` processes. The real one is [`ProcessRunner`]; tests replay fixtures.
pub trait Runner: Send + Sync {
    /// Runs `ardia <args>` to its end, or kills it after `timeout`.
    fn run(&self, args: &[String], timeout: Duration) -> Result<Output, RunFailure>;
    /// [`Runner::run`] that also kills the process (and its children) when `cancel` fires, and
    /// answers [`RunFailure::Cancelled`]. A runner that can not stop a call midway only looks at
    /// the token before it starts.
    fn run_cancellable(
        &self,
        args: &[String],
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<Output, RunFailure> {
        if cancel.is_cancelled() {
            return Err(RunFailure::Cancelled);
        }
        self.run(args, timeout)
    }
    /// [`Runner::run_cancellable`] with `input` written to the process's stdin, which is then
    /// closed. For values that must never be in the argv, where any local process can read them
    /// (`ps`): a vault value is sent this way. A runner that cannot send input refuses.
    fn run_with_input(
        &self,
        args: &[String],
        input: &[u8],
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<Output, RunFailure> {
        let _ = (args, input, timeout, cancel);
        Err(RunFailure::Spawn("this runner cannot send input".into()))
    }
    /// Starts `ardia <args>` and reads its stdout as it comes.
    fn watch(&self, args: &[String]) -> Result<Box<dyn LineStream>, RunFailure>;
    /// Where the `ardia` command is, if it is installed.
    fn executable(&self) -> Option<PathBuf>;
}

// ---- the real process runner ----

/// The folders searched for `ardia`: the entries of `path`, then `~/.local/bin` (where Ardia's
/// "Command line" setting installs it).
pub fn search_dirs(path: &str, home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::split_paths(path)
        .filter(|d| !d.as_os_str().is_empty())
        .collect();
    if let Some(home) = home {
        let local = home.join(".local").join("bin");
        if !dirs.contains(&local) {
            dirs.push(local);
        }
    }
    dirs
}

/// The first executable file called `name` in `dirs`.
pub fn find_executable(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().find_map(|dir| {
        let plain = dir.join(name);
        #[cfg(windows)]
        for ext in ["exe", "cmd", "bat", "com"] {
            let candidate = plain.with_extension(ext);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
        is_executable(&plain).then_some(plain)
    })
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Runs the real `ardia` command.
pub struct ProcessRunner {
    /// `Some`: the search path (tests). `None`: the login-shell PATH the harness gets.
    fixed_path: Option<String>,
    home: Option<PathBuf>,
    resolved: OnceLock<String>,
}
impl ProcessRunner {
    /// The app's runner: the login-shell PATH (what the harness gets) plus `~/.local/bin`.
    pub fn real() -> Self {
        Self {
            fixed_path: None,
            home: crate::scm::shell::dirs_home().map(PathBuf::from),
            resolved: OnceLock::new(),
        }
    }
    /// A runner that looks in `path` and `home/.local/bin` only, and touches no login shell.
    pub fn with_search(path: impl Into<String>, home: Option<PathBuf>) -> Self {
        Self {
            fixed_path: Some(path.into()),
            home,
            resolved: OnceLock::new(),
        }
    }
    fn path(&self) -> &str {
        match &self.fixed_path {
            Some(path) => path,
            None => self
                .resolved
                .get_or_init(crate::scm::shell::gui_search_path),
        }
    }
    fn command(&self, args: &[String]) -> Result<Command, RunFailure> {
        let exe = self.executable().ok_or(RunFailure::NotFound)?;
        let mut command = Command::new(exe);
        command.args(args).stdin(Stdio::null());
        if self.fixed_path.is_none() {
            crate::scm::shell::apply_gui_env(&mut command);
        }
        // The `ardia` script may need `node` from the same PATH.
        command.env("PATH", self.path());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Its own process group, so a timeout kills the whole tree.
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        Ok(command)
    }
}
impl Runner for ProcessRunner {
    fn executable(&self) -> Option<PathBuf> {
        find_executable(&search_dirs(self.path(), self.home.as_deref()), "ardia")
    }

    fn run(&self, args: &[String], timeout: Duration) -> Result<Output, RunFailure> {
        self.run_cancellable(args, timeout, &CancelToken::new())
    }

    fn run_cancellable(
        &self,
        args: &[String],
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<Output, RunFailure> {
        self.run_process(args, None, timeout, cancel)
    }

    fn run_with_input(
        &self,
        args: &[String],
        input: &[u8],
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<Output, RunFailure> {
        self.run_process(args, Some(input), timeout, cancel)
    }

    fn watch(&self, args: &[String]) -> Result<Box<dyn LineStream>, RunFailure> {
        self.watch_process(args)
    }
}

impl ProcessRunner {
    fn run_process(
        &self,
        args: &[String],
        input: Option<&[u8]>,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<Output, RunFailure> {
        if cancel.is_cancelled() {
            return Err(RunFailure::Cancelled);
        }
        let mut command = self.command(args)?;
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        if input.is_some() {
            command.stdin(Stdio::piped());
        }
        let mut child = command
            .spawn()
            .map_err(|e| RunFailure::Spawn(e.to_string()))?;
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            // Written on a thread so a process that does not read cannot hold the call; the copy
            // is wiped when the thread ends, and dropping the pipe closes the process's stdin.
            let data = zeroize::Zeroizing::new(input.to_vec());
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = stdin.write_all(&data);
            });
        }
        let out = drain(child.stdout.take(), MAX_OUTPUT);
        let err = drain(child.stderr.take(), 64 * 1024);
        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if cancel.is_cancelled() => {
                    kill_tree(&mut child);
                    return Err(RunFailure::Cancelled);
                }
                Ok(None) if Instant::now() >= deadline => {
                    kill_tree(&mut child);
                    return Err(RunFailure::TimedOut);
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(e) => return Err(RunFailure::Spawn(e.to_string())),
            }
        };
        // A grandchild that keeps the pipe open must not hold the call: take what is there.
        let grace = Duration::from_secs(2);
        let (stdout, too_large) = out.recv_timeout(grace).unwrap_or_default();
        if too_large {
            return Err(RunFailure::TooLarge);
        }
        Ok(Output {
            code: status.code().unwrap_or(-1),
            stdout,
            stderr: err.recv_timeout(grace).unwrap_or_default().0,
        })
    }

    fn watch_process(&self, args: &[String]) -> Result<Box<dyn LineStream>, RunFailure> {
        let mut command = self.command(args)?;
        command.stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|e| RunFailure::Spawn(e.to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| RunFailure::Spawn("no stdout".into()))?;
        Ok(Box::new(ChildStream {
            child: Arc::new(Mutex::new(child)),
            lines: BufReader::new(stdout),
        }))
    }
}

/// Reads a pipe to its end on a thread and sends the text once, with whether more than `limit`
/// bytes came (the rest is read and dropped, so the process never blocks on a full pipe).
fn drain<R: Read + Send + 'static>(
    pipe: Option<R>,
    limit: usize,
) -> mpsc::Receiver<(String, bool)> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut over = false;
        if let Some(mut pipe) = pipe {
            let mut chunk = [0u8; 16 * 1024];
            while let Ok(n) = pipe.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                if bytes.len() + n <= limit {
                    bytes.extend_from_slice(&chunk[..n]);
                } else {
                    over = true;
                }
            }
        }
        let _ = sender.send((String::from_utf8_lossy(&bytes).into_owned(), over));
    });
    receiver
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: the child leads its own process group (`process_group(0)`).
    unsafe {
        libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        // `ardia` is a script that starts other processes: take the whole tree down.
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

struct ChildStream {
    child: Arc<Mutex<Child>>,
    lines: BufReader<std::process::ChildStdout>,
}
impl LineStream for ChildStream {
    fn next_line(&mut self) -> Option<String> {
        let mut line = String::new();
        match self.lines.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim_end().to_owned()),
        }
    }
    fn stopper(&self) -> Box<dyn Fn() + Send + Sync> {
        let child = self.child.clone();
        Box::new(move || {
            if let Ok(mut child) = child.lock() {
                kill_tree(&mut child);
            }
        })
    }
}
impl Drop for ChildStream {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock() {
            kill_tree(&mut child);
        }
    }
}

// ---- reading the replies ----

/// Why an `ardia` call gave no data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// There is no `ardia` command.
    NotInstalled,
    /// Exit 2: Ardia, or the browse daemon, can not be reached.
    Unreachable(String),
    /// Ardia answered that its Control setting is off.
    ControlOff,
    /// Exit 1 or `success: false`: the command was refused or failed. `code` is Ardia's code
    /// (`tab_asleep`, `stale_ref`, ...).
    Refused {
        code: Option<String>,
        message: String,
        /// The reply's `data` (`null` when there was none): some refusals carry details, such as
        /// the `missing` events of `input_not_delivered`. Read only through the adapter.
        data: Box<Value>,
    },
    TimedOut,
    /// The call's work budget was spent before this command: no process was started.
    BudgetSpent,
    /// The user pressed Stop: the process was killed.
    Cancelled,
    /// The output was not the shape section 12b records.
    Malformed(String),
}

/// What `ardia tabs close` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReply {
    Closed,
    /// The page asks the user whether to leave it: the tab is still open.
    Asking,
}

/// The code of [`Failure::users_tab`].
const USERS_TAB: &str = "users_tab";

impl Failure {
    /// Not closed, because the user made the tab their own.
    pub fn users_tab() -> Self {
        Self::Refused {
            code: Some(USERS_TAB.into()),
            message: "The user pinned this tab or moved it out of the zptah group, so it is theirs now and stays open. Close it only when they ask for it.".into(),
            data: Box::new(Value::Null),
        }
    }
    pub fn is_users_tab(&self) -> bool {
        matches!(self, Self::Refused { code: Some(code), .. } if code == USERS_TAB)
    }
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Refused { code, .. } => code.as_deref(),
            _ => None,
        }
    }
    /// A sentence for the tool error, never including page content beyond Ardia's own message.
    pub fn text(&self) -> String {
        match self {
            Self::NotInstalled => "The `ardia` command was not found.".into(),
            Self::Unreachable(_) => "Ardia can not be reached (it is not running).".into(),
            Self::ControlOff => "Control is off in Ardia.".into(),
            Self::Refused { message, .. } => clip(message, 400),
            Self::TimedOut => "An Ardia command took too long and was stopped, so this action may not have finished. Try the action again. If it keeps timing out, quit and reopen Ardia.".into(),
            Self::BudgetSpent => "The time for this call ran out before the next Ardia command, which was not started. Try the action again. If it keeps happening, quit and reopen Ardia.".into(),
            Self::Cancelled => "The user stopped the browser.".into(),
            Self::Malformed(why) => format!("Ardia sent a reply zptah can not read ({why})."),
        }
    }
}
fn clip(text: &str, max: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect()
}

/// The `ardia` command as the rest of the backend uses it.
#[derive(Clone)]
pub struct Cli {
    runner: Arc<dyn Runner>,
}
impl Cli {
    pub fn new(runner: Arc<dyn Runner>) -> Self {
        Self { runner }
    }
    pub fn runner(&self) -> &Arc<dyn Runner> {
        &self.runner
    }

    /// [`Cli::exec`] with `input` on the process's stdin (never in the argv).
    fn exec_input(
        &self,
        args: Vec<String>,
        input: &[u8],
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<Output, Failure> {
        let Some(timeout) = super::budget::clamp(timeout) else {
            return Err(Failure::BudgetSpent);
        };
        self.runner
            .run_with_input(&args, input, timeout, cancel)
            .map_err(|failure| match failure {
                RunFailure::NotFound => Failure::NotInstalled,
                RunFailure::TimedOut => Failure::TimedOut,
                RunFailure::Cancelled => Failure::Cancelled,
                RunFailure::TooLarge => {
                    Failure::Malformed("the output was over the size limit".into())
                }
                RunFailure::Spawn(why) => Failure::Malformed(why),
            })
    }

    /// [`Cli::browse_cancellable`] for a call whose values are secret (a vault value): the
    /// command goes to `ardia browse --session S --json batch --bail` as one JSON line on stdin,
    /// `[cmd..., "--", values...]`, so no value is in the argv. The reply of its one command is
    /// answered like [`Cli::browse`]'s.
    pub fn browse_secret(
        &self,
        session: &str,
        cmd: &[&str],
        values: &[&str],
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<Value, Failure> {
        let args = browse_args(session, &["batch", "--bail"], &[]);
        let line = secret_batch_line(cmd, values);
        let out = self.exec_input(args, line.as_bytes(), timeout, cancel)?;
        // `batch --json` answers a bare list, one `{command,success,result|error,code}` per
        // command, not the `{success,data}` envelope of the other commands.
        if let Ok(list @ Value::Array(_)) = serde_json::from_str::<Value>(out.stdout.trim()) {
            return first_batch_reply(list);
        }
        let data = parse_browse(&out)?;
        first_batch_reply(data)
    }

    fn exec(
        &self,
        args: Vec<String>,
        timeout: Duration,
        cancel: Option<&CancelToken>,
    ) -> Result<Output, Failure> {
        // One tool call has a work budget (`gate::WORK_BUDGET`): a command never outlives it, and
        // none starts once it is spent.
        let Some(timeout) = super::budget::clamp(timeout) else {
            return Err(Failure::BudgetSpent);
        };
        let result = match cancel {
            Some(cancel) => self.runner.run_cancellable(&args, timeout, cancel),
            None => self.runner.run(&args, timeout),
        };
        result.map_err(|failure| match failure {
            RunFailure::NotFound => Failure::NotInstalled,
            RunFailure::TimedOut => Failure::TimedOut,
            RunFailure::Cancelled => Failure::Cancelled,
            RunFailure::TooLarge => Failure::Malformed("the output was over the size limit".into()),
            RunFailure::Spawn(why) => Failure::Malformed(why),
        })
    }

    /// `ardia browse --session S --json <cmd...> [-- <values...>]`: the reply's `data`. `cmd` is
    /// the command and its flags (zptah's own words, a selector for `-s`); `values` are what a
    /// Mono supplied or what is data to the command, passed after a `--`.
    pub fn browse(&self, session: &str, cmd: &[&str], values: &[&str]) -> Result<Value, Failure> {
        self.browse_cancellable(session, cmd, values, BROWSE_TIMEOUT, None)
    }
    pub fn browse_timeout(
        &self,
        session: &str,
        cmd: &[&str],
        values: &[&str],
        timeout: Duration,
    ) -> Result<Value, Failure> {
        self.browse_cancellable(session, cmd, values, timeout, None)
    }
    /// [`Cli::browse`] that the user's Stop can kill (`cancel` fires: [`Failure::Cancelled`]).
    pub fn browse_cancellable(
        &self,
        session: &str,
        cmd: &[&str],
        values: &[&str],
        timeout: Duration,
        cancel: Option<&CancelToken>,
    ) -> Result<Value, Failure> {
        let args = browse_args(session, cmd, values);
        let out = self.exec(args, timeout, cancel)?;
        parse_browse(&out)
    }
}

/// The JSON line of a secret batch call: `[cmd..., "--", values...]`, ending with a newline. The
/// buffer is wiped when dropped.
pub fn secret_batch_line(cmd: &[&str], values: &[&str]) -> zeroize::Zeroizing<String> {
    let mut words: Vec<&str> = cmd.to_vec();
    if !values.is_empty() {
        words.push("--");
        words.extend_from_slice(values);
    }
    let mut line = serde_json::to_string(&words).unwrap_or_default();
    line.push('\n');
    zeroize::Zeroizing::new(line)
}

/// The reply of the one command of a batch. `ardia browse --json batch` answers a list with one
/// item per command, `{command, success, result, error?, code?}` (checked on a real Ardia; the
/// command is echoed with its values masked). A failed command is a refusal, like a failed
/// [`Cli::browse`]; any other shape is malformed.
fn first_batch_reply(data: Value) -> Result<Value, Failure> {
    let Some(first) = data.as_array().and_then(|list| list.first()) else {
        return Err(Failure::Malformed("the batch answered no command".into()));
    };
    match first.get("success").and_then(Value::as_bool) {
        Some(true) => Ok(first["result"].clone()),
        Some(false) => Err(Failure::Refused {
            code: first["code"].as_str().map(str::to_owned),
            message: first["error"]
                .as_str()
                .filter(|m| !m.is_empty())
                .unwrap_or("the command failed")
                .to_owned(),
            data: Box::new(first["result"].clone()),
        }),
        None => Err(Failure::Malformed(
            "the batch answered a command without success".into(),
        )),
    }
}

/// The `data` of one `ardia browse --json` reply, or why it failed.
fn parse_browse(out: &Output) -> Result<Value, Failure> {
    let reply: Option<Value> = serde_json::from_str(out.stdout.trim()).ok();
    let message = |reply: &Option<Value>| {
        reply
            .as_ref()
            .and_then(|r| r["error"].as_str())
            .map(str::to_owned)
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| first_line(&out.stderr, &out.stdout))
    };
    if out.code == EXIT_UNREACHABLE {
        return Err(Failure::Unreachable(message(&reply)));
    }
    let Some(reply) = reply else {
        return Err(if out.code == 0 {
            Failure::Malformed("not JSON".into())
        } else {
            Failure::Refused {
                code: None,
                message: message(&None),
                data: Box::new(Value::Null),
            }
        });
    };
    if out.code == 0 && reply["success"] == true {
        return Ok(reply["data"].clone());
    }
    Err(Failure::Refused {
        code: reply["code"].as_str().map(str::to_owned),
        data: Box::new(reply["data"].clone()),
        message: message(&Some(reply)),
    })
}

impl Cli {
    /// `ardia call <method> --params J --json`: the bare result.
    pub fn call(&self, method: &str, params: &Value) -> Result<Value, Failure> {
        self.call_timeout(method, params, QUICK_TIMEOUT)
    }
    pub fn call_timeout(
        &self,
        method: &str,
        params: &Value,
        timeout: Duration,
    ) -> Result<Value, Failure> {
        let args = vec![
            "call".to_owned(),
            method.to_owned(),
            "--params".to_owned(),
            params.to_string(),
            "--json".to_owned(),
        ];
        self.bare(args, timeout)
    }

    /// `ardia call <method> --json` with no `--params` (the methods that take none, `windows`).
    pub fn call_without_params(&self, method: &str) -> Result<Value, Failure> {
        self.call_without_params_timeout(method, QUICK_TIMEOUT)
    }
    /// [`Cli::call_without_params`] with its own timeout (the cleanup after a Stop is short).
    pub fn call_without_params_timeout(
        &self,
        method: &str,
        timeout: Duration,
    ) -> Result<Value, Failure> {
        let args = vec!["call".to_owned(), method.to_owned(), "--json".to_owned()];
        self.bare(args, timeout)
    }

    /// `ardia tabs open <url> --profile P --json`: the new tab's id (`results[0].tabs[0]`).
    pub fn tabs_open(&self, url: &str, profile: &str) -> Result<String, Failure> {
        let refuse = |message: String| Failure::Refused {
            code: None,
            message,
            data: Box::new(Value::Null),
        };
        let url = web_url(url).map_err(refuse)?;
        let profile = plain_value("profile", profile).map_err(refuse)?;
        let url = url.as_str();
        let args = ["tabs", "open", url, "--profile", profile, "--json"]
            .into_iter()
            .map(String::from)
            .collect();
        let reply = self.bare(args, QUICK_TIMEOUT)?;
        reply["results"][0]["tabs"][0]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Failure::Malformed("no tab id in the open reply".into()))
    }
    /// `ardia tabs close <id> --json`. An accepted close is not always a closed tab: a page can
    /// ask whether to leave it.
    pub fn tabs_close(&self, id: &str) -> Result<CloseReply, Failure> {
        let args = ["tabs", "close", id, "--json"]
            .into_iter()
            .map(String::from)
            .collect();
        let reply = self.bare(args, QUICK_TIMEOUT)?;
        Ok(if reply["results"][0]["outcomes"][id] == "asking" {
            CloseReply::Asking
        } else {
            CloseReply::Closed
        })
    }

    /// The commands whose reply is a bare JSON value (`call`, `tabs ...`).
    fn bare(&self, args: Vec<String>, timeout: Duration) -> Result<Value, Failure> {
        let out = self.exec(args, timeout, None)?;
        match out.code {
            0 => {
                let reply: Value = serde_json::from_str(out.stdout.trim())
                    .map_err(|_| Failure::Malformed("not JSON".into()))?;
                // `tabs open|close` answer `{ok: false, ...}` for a refused operation.
                if reply["ok"] == false {
                    return Err(Failure::Refused {
                        code: None,
                        message: first_line(&out.stderr, &out.stdout),
                        data: Box::new(Value::Null),
                    });
                }
                Ok(reply)
            }
            EXIT_UNREACHABLE => Err(Failure::Unreachable(first_line(&out.stderr, &out.stdout))),
            _ => {
                let text = format!("{}{}", out.stderr, out.stdout);
                if text.contains(CONTROL_OFF) {
                    Err(Failure::ControlOff)
                } else {
                    Err(Failure::Refused {
                        code: None,
                        message: first_line(&out.stderr, &out.stdout),
                        data: Box::new(Value::Null),
                    })
                }
            }
        }
    }
}

fn first_line(stderr: &str, stdout: &str) -> String {
    stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| clip(l, 300))
        .unwrap_or_default()
}

/// The argv of one `ardia browse` call: `browse --session S --json <cmd...> [-- <values...>]`.
/// Nothing follows the values, and `--` is sent only when there are values.
pub fn browse_args(session: &str, cmd: &[&str], values: &[&str]) -> Vec<String> {
    let mut args: Vec<String> = ["browse", "--session", session, "--json"]
        .into_iter()
        .map(String::from)
        .collect();
    args.extend(cmd.iter().map(|a| a.to_string()));
    if !values.is_empty() {
        args.push("--".into());
        args.extend(values.iter().map(|a| a.to_string()));
    }
    args
}

/// `{"session": s, ...}` helper for the hold and release calls.
pub fn session_params(session: &str, extra: Value) -> Value {
    let mut params = json!({"session": session});
    if let (Some(map), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
        map.extend(extra.clone());
    }
    params
}

#[cfg(test)]
mod secret_tests {
    use super::*;

    #[test]
    fn a_secret_call_is_one_json_line_and_its_reply_is_unwrapped() {
        let line = secret_batch_line(&["fill"], &["@e4", "fake \"vault\" value"]);
        assert_eq!(
            line.as_str(),
            "[\"fill\",\"--\",\"@e4\",\"fake \\\"vault\\\" value\"]\n"
        );
        let args = browse_args("s1", &["batch", "--bail"], &[]);
        assert!(!args.iter().any(|a| a.contains("vault")), "{args:?}");

        // The shape the real `ardia browse --json batch` prints (checked against Ardia).
        let real = json!([{"command": ["fill", "@e3", "--", "••••"], "success": true,
            "result": {"filled": "@e3", "sensitive": true}}]);
        assert_eq!(
            first_batch_reply(real).unwrap(),
            json!({"filled": "@e3", "sensitive": true})
        );
        let real_fail = json!([{"command": ["fill"], "success": false, "result": null,
            "error": "Unknown ref: e99", "code": "unknown_ref"}]);
        assert!(matches!(
            first_batch_reply(real_fail),
            Err(Failure::Refused { code: Some(c), .. }) if c == "unknown_ref"
        ));
        // Anything else is not guessed at.
        for other in [
            json!([]),
            json!({"results": [{"success": true, "result": 1}]}),
            json!({"filled": true}),
            json!([{"result": 1}]),
        ] {
            assert!(
                matches!(first_batch_reply(other.clone()), Err(Failure::Malformed(_))),
                "{other}"
            );
        }
    }
}
