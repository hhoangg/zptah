//! The provider's stdout, as lines for the run loop plus an exact byte count.
//!
//! The run loop must know when everything the provider wrote before some moment
//! has reached it (see `Intake::written`). A channel alone cannot say that: text can
//! still sit in the OS pipe, or in the reader thread between a read and a send.
//! So bytes are counted where they cross each boundary:
//!
//! - `read`: bytes the reader took from the pipe;
//! - `delivered`: bytes of the lines the run loop received.
//!
//! `written` is `read` plus what the pipe still holds, so it covers every byte that
//! reached the kernel pipe. When `delivered` reaches a `written` value taken earlier,
//! all of those bytes have been received. Text a provider still holds in its own
//! buffers when it calls a tool is outside what the app can see, so providers that
//! buffer their stdout are not covered.
use super::*;
use std::process::ChildStdout;
use std::sync::Condvar;

/// Test only: a request environment entry naming a file; the reader waits while it exists.
#[cfg(test)]
pub(super) const HOLD_READER: &str = "MONOCODE_TEST_HOLD_READER";

pub(super) type Item = Result<Vec<u8>, String>;

/// Where the pipe's unread byte count comes from; `None` once the reader is done.
#[cfg(unix)]
type Source = std::os::fd::RawFd;
#[cfg(windows)]
type Source = usize;

#[derive(Default)]
struct Counts {
    read: u64,
    delivered: u64,
    source: Option<Source>,
}

pub(super) struct Intake {
    counts: Mutex<Counts>,
    /// Signalled whenever `read` or `delivered` grows (tests wait on it).
    changed: Condvar,
}

impl Intake {
    fn counts(&self) -> std::sync::MutexGuard<'_, Counts> {
        self.counts.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Bytes the provider has written to stdout so far, at least.
    pub fn written(&self) -> u64 {
        let counts = self.counts();
        // The reader reads under this lock on unix, so the two parts cannot
        // be counted twice or missed. See `read_chunk` for Windows.
        counts.read + counts.source.map_or(0, unread)
    }

    /// Test only: waits until `ready` holds for the counts; `false` on timeout.
    #[cfg(all(test, unix))]
    fn wait_for(&self, timeout: Duration, ready: impl Fn(&Counts) -> bool) -> bool {
        let guard = self.counts();
        let (_guard, result) = self
            .changed
            .wait_timeout_while(guard, timeout, |counts| !ready(counts))
            .unwrap_or_else(|e| e.into_inner());
        !result.timed_out()
    }

    /// Bytes of the lines received through `Lines` so far.
    pub fn delivered(&self) -> u64 {
        self.counts().delivered
    }
}

#[cfg(unix)]
fn unread(fd: Source) -> u64 {
    let mut bytes: libc::c_int = 0;
    // SAFETY: `fd` is the open stdout pipe: the reader clears `source` under the
    // lock held here before it closes the pipe. FIONREAD only writes an int.
    let result = unsafe { libc::ioctl(fd, libc::FIONREAD as _, &mut bytes) };
    if result == 0 {
        bytes.max(0) as u64
    } else {
        0
    }
}

#[cfg(windows)]
fn unread(handle: Source) -> u64 {
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut bytes = 0u32;
    // SAFETY: `handle` is the open stdout pipe: the reader clears `source` under
    // the lock held here before it closes the pipe.
    let ok = unsafe {
        PeekNamedPipe(
            handle as *mut std::ffi::c_void,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut bytes,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        bytes as u64
    } else {
        0
    }
}

/// Lines from the provider, counted as they are received.
pub(super) struct Lines {
    rx: mpsc::Receiver<Item>,
    intake: Arc<Intake>,
}

impl Lines {
    /// A receiver that never yields, for a `Wire` being torn down.
    pub fn closed() -> Self {
        let (_, rx) = mpsc::channel();
        Self {
            rx,
            intake: Arc::new(Intake {
                counts: Mutex::default(),
                changed: Condvar::new(),
            }),
        }
    }

    pub fn intake(&self) -> &Intake {
        &self.intake
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Item, mpsc::RecvTimeoutError> {
        self.rx
            .recv_timeout(timeout)
            .inspect(|item| self.count(item))
    }

    pub fn try_recv(&self) -> Result<Item, mpsc::TryRecvError> {
        self.rx.try_recv().inspect(|item| self.count(item))
    }

    fn count(&self, item: &Item) {
        if let Ok(line) = item {
            self.intake.counts().delivered += line.len() as u64;
            self.intake.changed.notify_all();
        }
    }
}

/// Starts the thread that turns `stdout` into lines.
///
/// Tests can keep the reader from touching the pipe while a file exists (`hold`),
/// to place text deterministically "written but not read yet".
pub(super) fn spawn(
    stdout: ChildStdout,
    #[cfg(test)] hold: Option<PathBuf>,
) -> (Lines, thread::JoinHandle<()>) {
    // Unbounded on purpose: the reader must keep draining the child while the run loop
    // is busy (for example in a blocked stdin write), or a single-threaded child stops
    // reading its stdin and the two pipes deadlock.
    let (tx, rx) = mpsc::channel();
    let intake = Arc::new(Intake {
        counts: Mutex::new(Counts {
            source: source_of(&stdout),
            ..Counts::default()
        }),
        changed: Condvar::new(),
    });
    let shared = intake.clone();
    let reader = thread::spawn(move || {
        read_lines(
            stdout,
            &shared,
            tx,
            #[cfg(test)]
            hold,
        )
    });
    (Lines { rx, intake }, reader)
}

#[cfg(unix)]
fn source_of(stdout: &ChildStdout) -> Option<Source> {
    use std::os::fd::AsRawFd;
    Some(stdout.as_raw_fd())
}

#[cfg(windows)]
fn source_of(stdout: &ChildStdout) -> Option<Source> {
    use std::os::windows::io::AsRawHandle;
    Some(stdout.as_raw_handle() as usize)
}

/// Read each complete JSON line without a size cap, as the Tauri transport did:
/// history and tool snapshots can be large.
fn read_lines(
    mut stdout: ChildStdout,
    intake: &Intake,
    tx: mpsc::Sender<Item>,
    #[cfg(test)] hold: Option<PathBuf>,
) {
    // Declared after `stdout` (a parameter), so it runs first, also on a panic.
    let _forget_pipe = ForgetPipe(intake);
    let mut carry = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    'read: loop {
        match read_chunk(
            &mut stdout,
            &mut chunk,
            intake,
            #[cfg(test)]
            hold.as_deref(),
        ) {
            Ok(0) => {
                if !carry.is_empty() {
                    let _ = tx.send(Ok(carry));
                }
                break;
            }
            Ok(n) => {
                let mut rest = &chunk[..n];
                while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
                    carry.extend_from_slice(&rest[..=end]);
                    if tx.send(Ok(std::mem::take(&mut carry))).is_err() {
                        break 'read;
                    }
                    rest = &rest[end + 1..];
                }
                carry.extend_from_slice(rest);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                let _ = tx.send(Err(error.to_string()));
                break;
            }
        }
    }
}

/// Clears the pipe handle before `stdout` closes (also when the reader panics), so
/// `unread` never sees a closed or reused descriptor.
struct ForgetPipe<'a>(&'a Intake);

impl Drop for ForgetPipe<'_> {
    fn drop(&mut self) {
        self.0.counts().source = None;
    }
}

/// Unix waits until the pipe is readable without the lock, then reads under it:
/// a byte is either unread in the pipe or already in `read`, never in between.
#[cfg(unix)]
fn read_chunk(
    stdout: &mut ChildStdout,
    chunk: &mut [u8],
    intake: &Intake,
    #[cfg(test)] hold: Option<&Path>,
) -> std::io::Result<usize> {
    use std::os::fd::AsRawFd;
    let mut poll = libc::pollfd {
        fd: stdout.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid `pollfd`; a negative timeout waits until it is ready or hung up.
    if unsafe { libc::poll(&mut poll, 1, -1) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    #[cfg(test)]
    while hold.is_some_and(|path| path.exists()) {
        thread::sleep(Duration::from_millis(1));
    }
    let mut counts = intake.counts();
    // Readable, at end of file or failed: this returns without blocking.
    let n = stdout.read(chunk)?;
    counts.read += n as u64;
    intake.changed.notify_all();
    Ok(n)
}

/// Windows cannot wait for a pipe without reading it, so a read cannot be done
/// under the lock. A byte returned by `read` and not yet counted is missed by
/// `written` for a moment: the order guarantee is slightly weaker there.
#[cfg(not(unix))]
fn read_chunk(
    stdout: &mut ChildStdout,
    chunk: &mut [u8],
    intake: &Intake,
    #[cfg(test)] hold: Option<&Path>,
) -> std::io::Result<usize> {
    #[cfg(test)]
    while hold.is_some_and(|path| path.exists()) {
        thread::sleep(Duration::from_millis(1));
    }
    let n = stdout.read(chunk)?;
    intake.counts().read += n as u64;
    intake.changed.notify_all();
    Ok(n)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A child that prints `lines` lines, then reports on stderr that it did and
    /// waits for stdin to close.
    fn printer(lines: usize) -> (std::process::Child, ChildStdout, std::process::ChildStderr) {
        let script = format!(
            "i=0; while [ $i -lt {lines} ]; do echo \"line $i\"; i=$((i+1)); done; echo done >&2; cat >/dev/null"
        );
        let mut child = Command::new("/bin/sh")
            .args(["-c", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        (child, stdout, stderr)
    }

    #[test]
    fn written_covers_bytes_the_run_loop_has_not_received() {
        // Many lines the run loop has not received yet: the reader holds them in
        // the channel, or they are still in the pipe.
        const LINES: usize = 40;
        let (mut child, stdout, stderr) = printer(LINES);
        let (lines, reader) = spawn(stdout, None);
        // Everything is in the pipe or beyond once the child says it wrote it.
        let mut report = String::new();
        BufReader::new(stderr).read_line(&mut report).unwrap();
        assert_eq!(report, "done\n");
        let total: u64 = (0..LINES).map(|i| format!("line {i}\n").len() as u64).sum();
        let written = lines.intake().written();
        assert_eq!(written, total, "every byte the child wrote is counted");
        assert!(
            lines.intake().delivered() < written,
            "nothing was received yet"
        );
        let mut seen = 0;
        while lines.intake().delivered() < written {
            let Ok(Ok(_)) = lines.recv_timeout(Duration::from_secs(60)) else {
                panic!("the output stopped after {seen} lines");
            };
            seen += 1;
        }
        assert_eq!(seen, LINES);
        assert_eq!(lines.intake().delivered(), total);
        drop(child.stdin.take());
        child.wait().unwrap();
        reader.join().unwrap();
        assert_eq!(
            lines.intake().written(),
            total,
            "a finished pipe adds nothing"
        );
    }

    #[test]
    fn a_line_split_across_reads_is_delivered_whole() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "printf 'ab'; read x; printf 'cd\\nef'"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (lines, reader) = spawn(child.stdout.take().unwrap(), None);
        // The reader has taken the first part before the second is even written.
        assert!(
            lines
                .intake()
                .wait_for(Duration::from_secs(10), |counts| counts.read == 2),
            "the first part never reached the reader"
        );
        assert_eq!(lines.intake().delivered(), 0);
        {
            use std::io::Write;
            let mut stdin = child.stdin.take().unwrap();
            writeln!(stdin).unwrap();
        }
        assert_eq!(
            lines
                .recv_timeout(Duration::from_secs(60))
                .unwrap()
                .unwrap(),
            b"abcd\n"
        );
        // The unterminated tail is still a line at end of file.
        assert_eq!(
            lines
                .recv_timeout(Duration::from_secs(60))
                .unwrap()
                .unwrap(),
            b"ef"
        );
        child.wait().unwrap();
        reader.join().unwrap();
        assert_eq!(lines.intake().delivered(), 7);
    }
}
