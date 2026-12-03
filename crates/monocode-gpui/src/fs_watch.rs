//! Recursive file-system change signals for a checkout, so Git status reads
//! again when something on disk changed instead of on a fixed timer.
//!
//! Every relevant event collapses into one pending signal; build output,
//! dependency folders and Git's object store never wake a reader.
use notify::{RecursiveMode, Watcher};
use std::path::{Component, Path, PathBuf};

/// Folders whose churn never changes what Git status shows.
const IGNORED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    ".next",
    ".turbo",
    ".cache",
    "__pycache__",
    ".venv",
    "DerivedData",
];
/// Parts of a Git directory that change without changing status.
const IGNORED_GIT_DIRS: &[&str] = &["objects", "logs", "lfs", "hooks"];

pub(crate) struct Watch {
    _watcher: notify::RecommendedWatcher,
}

/// Watches each existing root recursively. The receiver holds at most one
/// pending signal however many files changed. None if the platform watcher
/// can't start, so callers fall back to polling.
pub(crate) fn watch(roots: &[PathBuf]) -> Option<(Watch, async_channel::Receiver<()>)> {
    let (tx, rx) = async_channel::bounded(1);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if wakes_readers(&event) {
            let _ = tx.try_send(());
        }
    })
    .ok()?;
    let mut watching = false;
    for root in roots {
        if root.exists() && watcher.watch(root, RecursiveMode::Recursive).is_ok() {
            watching = true;
        }
    }
    watching.then_some((Watch { _watcher: watcher }, rx))
}

fn wakes_readers(event: &notify::Result<notify::Event>) -> bool {
    match event {
        Ok(event) => !event.kind.is_access() && event.paths.iter().any(|p| relevant(p)),
        // A dropped or overflowed event stream: read again to be safe.
        Err(_) => true,
    }
}

fn relevant(path: &Path) -> bool {
    if path
        .file_name()
        .is_some_and(|name| name == "index.lock" || name == ".DS_Store")
    {
        return false;
    }
    let mut in_git = false;
    for component in path.components() {
        let Component::Normal(name) = component else {
            continue;
        };
        let Some(name) = name.to_str() else {
            continue;
        };
        if in_git && IGNORED_GIT_DIRS.contains(&name) {
            return false;
        }
        if IGNORED_DIRS.contains(&name) {
            return false;
        }
        // A main checkout's `.git`, or a common dir such as `repo.git`.
        in_git = name == ".git" || name.ends_with(".git");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::relevant;
    use std::path::Path;

    #[test]
    fn source_index_and_refs_wake_readers_but_build_output_does_not() {
        assert!(relevant(Path::new("/repo/src/main.rs")));
        assert!(relevant(Path::new("/repo/.git/index")));
        assert!(relevant(Path::new("/repo/.git/HEAD")));
        assert!(relevant(Path::new("/repo/.git/refs/heads/main")));
        assert!(!relevant(Path::new("/repo/.git/objects/ab/cdef")));
        assert!(!relevant(Path::new("/repo/.git/index.lock")));
        assert!(!relevant(Path::new("/repo/target/debug/app")));
        assert!(!relevant(Path::new("/repo/web/node_modules/x/index.js")));
    }

    fn modified(path: &str) -> notify::Result<notify::Event> {
        Ok(
            notify::Event::new(notify::EventKind::Modify(notify::event::ModifyKind::Any))
                .add_path(path.into()),
        )
    }

    /// The filter is tested on synthetic events: a real FSEvents stream also reports
    /// the creation of the temp directory made just before it opened, at a time the
    /// OS chooses, so "nothing arrives" cannot be asserted on it without a sleep.
    #[test]
    fn build_output_and_dependency_events_do_not_wake_readers() {
        assert!(!super::wakes_readers(&modified("/repo/target/out.o")));
        assert!(!super::wakes_readers(&modified("/repo/node_modules/x.js")));
        assert!(!super::wakes_readers(&modified("/repo/.git/objects/ab/cd")));
        assert!(super::wakes_readers(&modified("/repo/main.rs")));
        assert!(super::wakes_readers(&Err(notify::Error::generic("lost"))));
        let access = Ok(notify::Event::new(notify::EventKind::Access(
            notify::event::AccessKind::Any,
        ))
        .add_path("/repo/main.rs".into()));
        assert!(!super::wakes_readers(&access));
    }

    #[test]
    fn an_edit_under_a_watched_root_signals_a_reader() {
        // Far above any healthy start of the OS stream; it only turns a hang into a message.
        const MAX_EDITS: u32 = 6000;
        let root = std::env::temp_dir().join(format!("monocode-fs-watch-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        // Canonical, as FSEvents reports /private/var for /var.
        let root = root.canonicalize().unwrap();
        let (_watch, changes) = super::watch(std::slice::from_ref(&root)).unwrap();
        // The stream opens at a time the OS chooses, so the edit is repeated until it
        // reports one. The wait ends on the signal, not on a fixed sleep.
        let mut edits = 0;
        while changes.is_empty() {
            edits += 1;
            assert!(
                edits <= MAX_EDITS,
                "no change signal after {MAX_EDITS} edits under {}",
                root.display()
            );
            std::fs::write(root.join("main.rs"), format!("fn main() {{ {edits} }}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // That at most one signal is pending is the bounded(1) channel's own guarantee,
        // so it is not asserted here.
        std::fs::remove_dir_all(&root).unwrap();
    }
}
