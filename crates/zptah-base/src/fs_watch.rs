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

pub struct Watch {
    _watcher: notify::RecommendedWatcher,
}

/// Watches each existing root recursively. The receiver holds at most one
/// pending signal however many files changed. None if the platform watcher
/// can't start, so callers fall back to polling.
pub fn watch(roots: &[PathBuf]) -> Option<(Watch, async_channel::Receiver<()>)> {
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

/// Watches the given files and folders, which may not exist yet: a missing one is seen through
/// its nearest existing ancestor folder, so its creation (or the creation of a missing folder on
/// the way to it, such as `.claude/`) signals. Only a change at or under a target, or the
/// creation of a folder on the way to one, signals. A folder seen through an ancestor is watched
/// one level deep only, so callers key the watch on [`watch_key`] and start a new one when it
/// changes: every folder made on the way to a target moves the watch one level closer.
/// Should the key change while the watch was starting (a folder made in between), the new watch
/// signals at once, so the caller reads again and re-keys. Unlike [`watch`] it never watches a
/// whole checkout, so it suits a few config paths.
pub fn watch_targets(targets: &[PathBuf]) -> Option<(Watch, async_channel::Receiver<()>)> {
    let (tx, rx) = async_channel::bounded(1);
    let wanted = targets.to_vec();
    let signal = tx.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if hits_targets(&event, &wanted) {
            let _ = signal.try_send(());
        }
    })
    .ok()?;
    let key = watch_key(targets);
    let mut watching = false;
    for (watched, _) in &key {
        let Some((path, mode)) = watched else {
            continue;
        };
        // Repeats (several targets under one missing folder) are harmless.
        watching |= watcher.watch(path, *mode).is_ok();
    }
    if watching && watch_key(targets) != key {
        let _ = tx.try_send(());
    }
    watching.then_some((Watch { _watcher: watcher }, rx))
}

/// See [`watch_key`].
pub type WatchKey = Vec<(Option<(PathBuf, RecursiveMode)>, bool)>;

/// The folder each target is watched through (the target itself, recursively, when it is a
/// folder; else its nearest existing ancestor folder, one level deep) and whether the target
/// exists. A watch from [`watch_targets`] is keyed on it, so creating a target, or any folder on
/// the way to one, gets a new watch that reaches one level further.
pub fn watch_key(targets: &[PathBuf]) -> WatchKey {
    targets
        .iter()
        .map(|target| {
            let watched = if target.is_dir() {
                Some((target.clone(), RecursiveMode::Recursive))
            } else {
                target
                    .ancestors()
                    .skip(1)
                    .find(|dir| dir.is_dir())
                    .map(|dir| (dir.to_path_buf(), RecursiveMode::NonRecursive))
            };
            (watched, target.exists())
        })
        .collect()
}

fn hits_targets(event: &notify::Result<notify::Event>, targets: &[PathBuf]) -> bool {
    match event {
        Ok(event) => {
            // A folder on the way to a target matters only when it appears, goes or is
            // renamed. Its own metadata (permissions, owner, times) changes nothing under
            // it: `Profile::env` sets the account folder's mode before each provider run,
            // and reading that as a change re-read Settings after every `claude mcp list`,
            // which started the next one, so the MCP page reloaded forever.
            let metadata = matches!(
                event.kind,
                notify::EventKind::Modify(notify::event::ModifyKind::Metadata(_))
            );
            !event.kind.is_access()
                && event.paths.iter().any(|path| {
                    relevant(path)
                        && targets.iter().any(|target| {
                            path.starts_with(target) || (!metadata && target.starts_with(path))
                        })
                })
        }
        Err(_) => true,
    }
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
    use std::path::{Path, PathBuf};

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

    fn metadata(path: &str, kind: notify::event::MetadataKind) -> notify::Result<notify::Event> {
        Ok(notify::Event::new(notify::EventKind::Modify(
            notify::event::ModifyKind::Metadata(kind),
        ))
        .add_path(path.into()))
    }

    fn created_folder(path: &str) -> notify::Result<notify::Event> {
        Ok(
            notify::Event::new(notify::EventKind::Create(notify::event::CreateKind::Folder))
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
    fn only_a_change_at_or_under_a_target_signals() {
        let targets = [
            PathBuf::from("/home/.claude/commands"),
            PathBuf::from("/home/.claude/settings.json"),
        ];
        let hit = |path: &str| super::hits_targets(&modified(path), &targets);
        assert!(hit("/home/.claude/commands"));
        assert!(hit("/home/.claude/commands/review.md"));
        assert!(hit("/home/.claude/settings.json"));
        assert!(!hit("/home/.claude/history.jsonl"));
        assert!(!hit("/home/.claude/settings.json.bak"));
        // A folder on the way to a target (made when the project had no `.claude/`) signals.
        assert!(hit("/home/.claude"));
        assert!(!hit("/home/other"));
        assert!(super::hits_targets(
            &created_folder("/home/.claude"),
            &targets
        ));
        // The account folder's mode set again before each provider run (an
        // ItemChangeOwner / IN_ATTRIB event on the folder itself) is no change.
        for change in [
            notify::event::MetadataKind::Any,
            notify::event::MetadataKind::Ownership,
            notify::event::MetadataKind::Permissions,
            notify::event::MetadataKind::WriteTime,
            notify::event::MetadataKind::Extended,
        ] {
            assert!(!super::hits_targets(
                &metadata("/home/.claude", change),
                &targets
            ));
            assert!(!super::hits_targets(&metadata("/home", change), &targets));
        }
        // At or under a target, any change still signals.
        assert!(super::hits_targets(
            &metadata(
                "/home/.claude/settings.json",
                notify::event::MetadataKind::Any
            ),
            &targets
        ));
        assert!(super::hits_targets(
            &Err(notify::Error::generic("lost")),
            &targets
        ));
    }

    #[test]
    fn a_target_made_after_the_watch_started_signals() {
        const MAX_EDITS: u32 = 6000;
        let root = std::env::temp_dir().join(format!("monocode-fs-targets-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let commands = root.join("commands");
        let (_watch, changes) = super::watch_targets(std::slice::from_ref(&commands)).unwrap();
        // The stream opens at a time the OS chooses: repeat the change until it reports one.
        let mut edits = 0;
        while changes.is_empty() {
            edits += 1;
            assert!(edits <= MAX_EDITS, "no signal for {}", commands.display());
            std::fs::create_dir_all(&commands).unwrap();
            std::fs::write(commands.join("review.md"), format!("go {edits}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_target_under_a_missing_folder_signals_when_the_folder_is_made() {
        const MAX_EDITS: u32 = 6000;
        let root =
            std::env::temp_dir().join(format!("monocode-fs-targets-deep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        // The project has no `.claude/` at all.
        let commands = root.join(".claude/commands");
        let targets = [commands.clone()];
        assert!(!super::watch_key(&targets)[0].1);
        let (_watch, changes) = super::watch_targets(&targets).unwrap();
        let mut edits = 0;
        while changes.is_empty() {
            edits += 1;
            assert!(edits <= MAX_EDITS, "no signal for {}", commands.display());
            std::fs::create_dir_all(&commands).unwrap();
            std::fs::write(commands.join("review.md"), format!("go {edits}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // The key changed, so the caller starts a new watch, which watches the folder itself.
        assert!(super::watch_key(&targets)[0].1);
        let (_again, changes) = super::watch_targets(&targets).unwrap();
        let nested = commands.join("team");
        std::fs::create_dir_all(&nested).unwrap();
        let mut edits = 0;
        while changes.is_empty() {
            edits += 1;
            assert!(edits <= MAX_EDITS, "no signal for {}", nested.display());
            std::fs::write(nested.join("ship.md"), format!("go {edits}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A folder on the way to a target made on its own (`mkdir .claude`, later
    /// `mkdir .claude/commands`): each signal re-keys the watch one level closer, so the
    /// second step, below the first watched folder, is still seen.
    #[test]
    fn a_target_two_missing_folders_deep_signals_when_they_are_made_one_at_a_time() {
        const MAX_EDITS: u32 = 6000;
        let root =
            std::env::temp_dir().join(format!("monocode-fs-targets-steps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let claude = root.join(".claude");
        let commands = claude.join("commands");
        let targets = [commands.clone()];
        let first = super::watch_key(&targets);
        assert_eq!(
            first[0].0.as_ref().map(|(p, _)| p.clone()),
            Some(root.clone())
        );
        let (watch, changes) = super::watch_targets(&targets).unwrap();
        // Step 1: only `.claude` appears. The target is still missing, but the key moves.
        let mut edits = 0;
        while changes.is_empty() {
            edits += 1;
            assert!(edits <= MAX_EDITS, "no signal for {}", claude.display());
            let _ = std::fs::remove_dir(&claude);
            std::fs::create_dir(&claude).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        drop((watch, changes));
        let second = super::watch_key(&targets);
        assert!(!second[0].1, "the target is still missing");
        assert_ne!(first, second, "a folder made on the way re-keys the watch");
        assert_eq!(
            second[0].0.as_ref().map(|(p, _)| p.clone()),
            Some(claude.clone())
        );
        // Step 2: the re-armed watch sees `commands/ship.md`, one level below `.claude`.
        let (_again, changes) = super::watch_targets(&targets).unwrap();
        let mut edits = 0;
        while changes.is_empty() {
            edits += 1;
            assert!(edits <= MAX_EDITS, "no signal for {}", commands.display());
            std::fs::create_dir_all(&commands).unwrap();
            std::fs::write(commands.join("ship.md"), format!("go {edits}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::remove_dir_all(&root).unwrap();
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
