//! A small text log of the web link's relay: every change of its state and every
//! relay error, in `web-link.log` next to the audit trail. They used to go to
//! stderr only, which a packaged app does not keep, so "Desktop did not answer"
//! could not be traced back to a reconnect. Lines carry the state and a short
//! reason, never message content. The reason is cleaned first: a URL loses its query and
//! fragment, and a word that looks like a token or secret is replaced. Rotated by size.
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// The log file, inside the host's data directory.
pub const FILE: &str = "web-link.log";
const MAX_BYTES: u64 = 1024 * 1024;
const REASON_CHARS: usize = 200;

static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Starts writing into `dir`. Until this runs, `log` lines only go to stderr.
pub fn init(dir: &Path) {
    if let Ok(mut current) = DIR.lock() {
        *current = Some(dir.to_path_buf());
    }
}

/// One line: a timestamp, `what` and a capped, single-line `detail`, in the file and on
/// stderr (as before). Never call it from a path that must not block on stderr.
pub fn log(what: &str, detail: &str) {
    let line = record(what, detail);
    eprintln!("{}", line.trim_end());
}

/// Like `log`, for the file only. State changes use it: the headless host holds the
/// stderr lock for its whole run, so printing there from the link thread would block it.
pub fn log_file_only(what: &str, detail: &str) {
    record(what, detail);
}

fn record(what: &str, detail: &str) -> String {
    let detail: String = clean(detail)
        .chars()
        .take(REASON_CHARS)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = format!("{} web link: {what} {detail}", crate::time::now_ms());
    if let Some(dir) = DIR.lock().ok().and_then(|dir| dir.clone()) {
        write_line(&dir, &line);
    }
    line
}

/// `detail` without URL queries and fragments (they can carry tokens) and without words that
/// look like credentials.
fn clean(detail: &str) -> String {
    // After a marker the value may be the next word ("Bearer abc", "token: abc").
    let mut skip_next = false;
    let mut out = Vec::new();
    for word in detail.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        if skip_next {
            // "Authorization: Bearer abc": the scheme word is followed by the value.
            skip_next = matches!(lower.as_str(), "bearer" | "basic");
            out.push("[redacted]".to_owned());
            continue;
        }
        if [
            "token",
            "secret",
            "bearer",
            "password",
            "authorization",
            "key=",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
        {
            let inline = word
                .split_once(['=', ':'])
                .is_some_and(|(_, value)| !value.is_empty());
            skip_next = !inline;
            out.push("[redacted]".to_owned());
            continue;
        }
        if word.contains("://") {
            out.push(word.split(['?', '#']).next().unwrap_or("").to_owned());
            continue;
        }
        out.push(word.to_owned());
    }
    out.join(" ")
}

fn write_line(dir: &Path, line: &str) {
    let path = dir.join(FILE);
    if fs::metadata(&path).is_ok_and(|meta| meta.len() >= MAX_BYTES) {
        let _ = fs::rename(&path, dir.join(format!("{FILE}.1")));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{}", line.trim_end());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_lose_their_query_and_credentials_are_replaced() {
        assert_eq!(
            clean("connect wss://relay.example/ws?ticket=abc#frag failed with token=xyz"),
            "connect wss://relay.example/ws failed with [redacted]"
        );
        assert_eq!(clean("plain reason"), "plain reason");
        assert_eq!(
            clean("sent Bearer abc123 ok"),
            "sent [redacted] [redacted] ok"
        );
        assert_eq!(
            clean("Authorization: Bearer abc123 failed"),
            "[redacted] [redacted] [redacted] failed"
        );
        assert_eq!(clean("token: abc123 done"), "[redacted] [redacted] done");
    }

    #[test]
    fn a_state_line_never_waits_for_stderr() {
        let (done, finished) = std::sync::mpsc::channel();
        // The headless host holds this lock for its whole run.
        let held = std::io::stderr().lock();
        let writer = std::thread::spawn(move || {
            log_file_only("state Connected", "");
            done.send(()).unwrap();
        });
        let returned = finished.recv_timeout(std::time::Duration::from_secs(30));
        drop(held);
        writer.join().unwrap();
        assert!(returned.is_ok(), "a state line blocked on the stderr lock");
    }

    #[test]
    fn lines_are_appended_and_the_file_rotates_by_size() {
        let dir = tempfile::tempdir().unwrap();
        write_line(dir.path(), "1 web link: state Connected");
        write_line(dir.path(), "2 web link: state Offline");
        let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert_eq!(
            text,
            "1 web link: state Connected\n2 web link: state Offline\n"
        );
        let big = "x".repeat(MAX_BYTES as usize);
        fs::write(dir.path().join(FILE), &big).unwrap();
        write_line(dir.path(), "3 web link: state Connecting");
        assert_eq!(
            fs::read_to_string(dir.path().join(FILE)).unwrap(),
            "3 web link: state Connecting\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join(format!("{FILE}.1"))).unwrap(),
            big
        );
    }
}
