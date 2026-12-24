//! A paired phone's project pages: worktrees, files, search, file reading with
//! syntax colours, changes and the commit sheet's Git actions. Ports of the
//! project handlers in mobileWorkspace.ts, mobileHighlight.ts and the Tauri
//! `mobile_list_dir` / `mobile_read_text_file` commands, replying with the same
//! JSON the phone (mobile/src/features/workspace/types.ts) reads.
//!
//! Everything here blocks: callers run it on a background executor. Deduping
//! and timing out Git actions is the caller's job, as is telling the Changes
//! panel that Git changed after an action.
#![allow(dead_code)]

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, atomic::AtomicBool},
};

use monocode_core::{
    composer,
    diff::{self, Line, LineKind},
    files::{self, ProjectFile},
    git,
    mobile::{
        denylist::DenyList,
        policy::{Code, DeviceContext, Failure},
    },
    provider::Kind,
    scm,
};
use serde_json::{Value, json};

use crate::syntax::LineHighlighter;

// ---------------------------------------------------------------------------
// Roots and worktrees

/// The project's checkout, or one of its other worktrees when the phone names
/// one, checked against the project's list rather than trusted (mobileWorktree).
pub(crate) fn resolve_root(cwd: &Path, worktree: Option<&str>) -> Result<PathBuf, Failure> {
    let Some(wanted) = worktree else {
        return Ok(cwd.to_path_buf());
    };
    let wanted = files::path_key(wanted);
    git::worktrees(cwd)
        .ok()
        .and_then(|trees| {
            trees
                .into_iter()
                .find(|tree| !tree.main && !tree.missing && files::path_key(&tree.path) == wanted)
        })
        .map(|tree| PathBuf::from(tree.path))
        .ok_or_else(|| "That worktree is no longer available".into())
}

/// The other working copies a phone can start a session in, as the desktop
/// composer's workspace picker lists them.
pub(crate) fn worktrees(cwd: &Path) -> Result<Value, Failure> {
    let worktrees: Vec<Value> = git::worktrees(cwd)?
        .into_iter()
        .filter(|tree| !tree.main && !tree.missing)
        .map(|tree| {
            let name = tree.branch.unwrap_or_else(|| project_name(&tree.path));
            json!({ "path": tree.path, "name": name })
        })
        .collect();
    Ok(json!({ "worktrees": worktrees }))
}

fn project_name(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
        .to_string()
}

// ---------------------------------------------------------------------------
// Files

/// A path a phone named under a working copy, refused when it resolves outside
/// it, through `..`, an absolute path or a symlink alike.
pub(crate) fn inside_root(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let root = root
        .canonicalize()
        .map_err(|_| "Project folder is unavailable".to_string())?;
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|_| "No such file or folder".to_string())?;
    if !path.starts_with(&root) {
        return Err("That is outside the project".into());
    }
    Ok(path)
}

/// The one error a denied path gets, whichever route met it.
fn denied() -> Failure {
    Code::PathDenied.failure()
}

/// `relative` (as the phone wrote it) and `path` (where it resolved) must both
/// pass the deny-list, symlink targets included.
fn allow(deny: &DenyList, root: &Path, relative: &str, path: &Path) -> Result<(), Failure> {
    deny.check(root, Path::new(relative))
        .and_then(|()| deny.check(root, path))
        .map_err(|_| denied())
}

/// One folder of a working copy, by its path relative to the root, without
/// the repository's own `.git` and without anything on the deny-list.
pub(crate) fn files(root: &Path, relative: &str, deny: &DenyList) -> Result<Value, Failure> {
    deny.check(root, Path::new(relative))
        .map_err(|_| denied())?;
    let dir = inside_root(root, relative)?;
    allow(deny, root, relative, &dir)?;
    let entries: Vec<Value> = files::list_dir(&dir)?
        .into_iter()
        .filter(|entry| entry.name != ".git" && deny.check(root, &dir.join(&entry.name)).is_ok())
        .map(|entry| json!({ "name": entry.name, "isDir": entry.is_dir, "ignored": entry.ignored }))
        .collect();
    Ok(json!({ "entries": entries }))
}

/// Files whose paths match a phone's search, best first, from the same index
/// and ranking as the desktop's quick open. The index lists files only.
pub(crate) fn search(root: &Path, query: &str, deny: &DenyList) -> Result<Value, Failure> {
    if query.trim().is_empty() {
        return Ok(json!({ "results": [] }));
    }
    // Denied paths (and everything under a denied folder) never reach the
    // ranking, so they cannot crowd out or show up in the results.
    let files: Vec<ProjectFile> = files::list_project_files(&root.to_string_lossy())?
        .into_iter()
        .filter(|file| !deny.is_denied_rel(&file.relative))
        .collect();
    let results: Vec<Value> = composer::rank_files(&files, query, 50)
        .into_iter()
        // A symlink in the index may still lead somewhere denied.
        .filter(|file| deny.check(root, Path::new(&file.relative)).is_ok())
        .map(|file| json!({ "path": file.relative, "name": file.name }))
        .collect();
    Ok(json!({ "results": results }))
}

/// Enough of a file to read on a phone: tens of thousands of lines, well
/// inside a reply's 8MB. Its colours, being larger, come separately.
const MOBILE_FILE_BYTES: usize = 1024 * 1024;

/// One text file of a working copy, by its path relative to the root or as a
/// transcript names it (`Composer.tsx`, `app.ts:12`), with the path it was
/// found at and its syntax colours. A large file comes plain with a
/// background highlight's ID for `file_highlight`.
///
/// Denied files are refused before anything is read or highlighted, so no
/// highlight job ever exists for one (a job holds colours of a file that
/// passed this check, and carries no path).
pub(crate) fn file(
    root: &Path,
    relative: &str,
    deny: &DenyList,
    owner: &JobOwner,
) -> Result<Value, Failure> {
    let read = |relative: &str| {
        // Checked as written first, so a denied name answers the same whether
        // or not it exists, then as resolved.
        deny.check(root, Path::new(relative))
            .map_err(|_| denied())?;
        let path = inside_root(root, relative)?;
        allow(deny, root, relative, &path)?;
        Ok(read_text(&path)?)
    };
    let (path, full) = match read(relative) {
        Ok(text) => (relative.to_string(), text),
        // A denial never falls back to guessing another file.
        Err(error) if error == denied() => return Err(error),
        Err(error) => {
            let resolved = resolve_openable(root, relative)
                .filter(|resolved| resolved != relative)
                .ok_or(error)?;
            let text = read(&resolved)?;
            (resolved, text)
        }
    };
    let mut cut = full.len().min(MOBILE_FILE_BYTES);
    while !full.is_char_boundary(cut) {
        cut -= 1;
    }
    let text = &full[..cut];
    let mut reply = json!({ "path": path, "text": text, "truncated": cut < full.len() });
    if let Some(highlighted) = highlight_file(&path, text) {
        reply["highlighted"] = highlighted.to_json();
    } else if text.len() > MAX_HIGHLIGHT_BYTES
        && let Some(job) = highlight_in_background(&path, text.to_string(), owner)
    {
        reply["highlightJob"] = json!(job);
    }
    Ok(reply)
}

/// read_text_file_sync: a reasonably sized UTF-8 file, refusing binaries.
fn read_text(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err("Not a file".into());
    }
    if meta.len() > scm::MAX_TEXT_FILE_BYTES {
        return Err(format!(
            "File is too large to edit (maximum {} MB).",
            scm::MAX_TEXT_FILE_BYTES / 1024 / 1024
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.contains(&0) {
        return Err("Binary files cannot be edited.".into());
    }
    String::from_utf8(bytes).map_err(|_| "File is not valid UTF-8.".into())
}

/// resolveOpenablePath, minimally: a reference as a transcript writes it,
/// without its `:line[:col]` or `#L` suffix, matched exactly, then by a unique
/// suffix, then by file name against the project index. Relative to `root`.
fn resolve_openable(root: &Path, href: &str) -> Option<String> {
    let hint = openable_hint(root, href);
    if hint.is_empty() {
        return None;
    }
    let files = files::list_project_files(&root.to_string_lossy()).unwrap_or_default();
    Some(pick_openable(&files, &hint).unwrap_or(hint))
}

fn openable_hint(root: &Path, href: &str) -> String {
    let mut value = href.trim().replace('\\', "/");
    if let Some(rest) = value.strip_prefix("file://") {
        value = rest.to_string();
    }
    value = strip_location(&value).to_string();
    let base = root.to_string_lossy().replace('\\', "/");
    let base = base.trim_end_matches('/');
    if !base.is_empty()
        && let Some(rest) = value.strip_prefix(&format!("{base}/"))
    {
        return rest.to_string();
    }
    value
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string()
}

/// `path` without a trailing `:12`, `:12:3`, `#L12` or `#L12-L20`.
fn strip_location(path: &str) -> &str {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some((head, tail)) = path.rsplit_once("#L") {
        let tail = tail
            .split_once("-L")
            .map_or(tail, |(a, b)| if digits(b) { a } else { "x" });
        if digits(tail) {
            return head;
        }
    }
    let mut out = path;
    for _ in 0..2 {
        match out.rsplit_once(':') {
            Some((head, tail)) if digits(tail) && !head.is_empty() => out = head,
            _ => break,
        }
    }
    out
}

fn pick_openable(files: &[ProjectFile], hint: &str) -> Option<String> {
    if let Some(file) = files.iter().find(|file| file.relative == hint) {
        return Some(file.relative.clone());
    }
    let suffix = format!("/{hint}");
    let ends = |file: &&ProjectFile| file.relative.ends_with(&suffix);
    let mut suffixed: Vec<_> = files
        .iter()
        .filter(|file| ends(file) || hint.ends_with(&file.relative))
        .collect();
    if suffixed.len() == 1 {
        return Some(suffixed[0].relative.clone());
    }
    let name = hint.rsplit('/').find(|part| !part.is_empty())?;
    let mut named: Vec<_> = files.iter().filter(|file| file.name == name).collect();
    if named.len() == 1 {
        return Some(named[0].relative.clone());
    }
    suffixed.retain(ends);
    let candidates = if suffixed.is_empty() {
        &mut named
    } else {
        &mut suffixed
    };
    candidates.sort_by_key(|file| file.relative.len());
    candidates.first().map(|file| file.relative.clone())
}

// ---------------------------------------------------------------------------
// Changes and Git

/// The uncommitted changes in a working copy, each with its unified diff and
/// syntax colours while a budget lasts. Echoes the worktree, so the phone can
/// tell these are the changes it asked for.
pub(crate) fn changes(
    root: &Path,
    worktree_echo: Option<&str>,
    deny: &DenyList,
) -> Result<Value, Failure> {
    let index = scm::diff_files(root)?;
    let mut budget: usize = 1_000_000;
    let mut files = Vec::new();
    for file in &index.files {
        let mut lines: Vec<Value> = Vec::new();
        let mut palette = None;
        // A sensitive file keeps its entry, path and status, but no content.
        let hidden = deny.check(root, Path::new(&file.relative)).is_err();
        if !hidden && budget > 0 && files.len() < 30 {
            let diff = scm::file_diff(root, &file.relative, !file.unstaged).ok();
            if let Some(diff) = diff.filter(|diff| {
                !diff.binary
                    && !diff.too_large
                    && diff.original.len() + diff.current.len() <= budget
            }) {
                budget -= diff.original.len() + diff.current.len();
                let unified =
                    diff::build_unified_file(&diff.original, &diff.current, diff::CONTEXT_DEFAULT);
                // Its syntax colours too; the diff is still worth sending without them.
                let highlighted = highlight_diff(
                    &file.relative,
                    &diff.original,
                    &diff.current,
                    &unified.lines,
                );
                let runs = match highlighted {
                    Some((colors, runs)) => {
                        palette = Some(colors);
                        runs
                    }
                    None => vec![None; unified.lines.len()],
                };
                lines = unified
                    .lines
                    .iter()
                    .zip(runs)
                    .map(|(line, runs)| diff_line_json(line, runs))
                    .collect();
            }
        }
        let status = match file.status.as_str() {
            "added" | "deleted" | "untracked" => file.status.as_str(),
            _ => "modified",
        };
        let mut entry = json!({
            "relative": file.relative,
            "status": status,
            "additions": file.additions,
            "deletions": file.deletions,
            "staged": file.staged,
            "unstaged": file.unstaged,
            "lines": lines,
        });
        if let Some(palette) = palette {
            entry["palette"] = json!(palette);
        }
        if hidden {
            entry["hidden"] = json!(true);
            entry["marker"] = json!("hidden: sensitive file");
        }
        files.push(entry);
    }
    let mut reply = json!({ "branch": index.branch.unwrap_or_default(), "files": files });
    if let Some(worktree) = worktree_echo {
        reply["worktreePath"] = json!(worktree);
    }
    Ok(reply)
}

fn diff_line_json(line: &Line, runs: Option<Runs>) -> Value {
    let kind = match line.kind {
        LineKind::Add => "add",
        LineKind::Del => "del",
        LineKind::Context => "context",
        LineKind::Hunk => "hunk",
    };
    let mut value = json!({
        "kind": kind,
        "text": line.text,
        "oldNumber": line.old_number,
        "newNumber": line.new_number,
    });
    if let Some(runs) = runs {
        value["runs"] = runs_json(&runs);
    }
    value
}

/// What the phone's commit sheet needs to offer what the desktop's Changes
/// panel would: the remote, how the branch stands, and its open pull request.
pub(crate) fn git(root: &Path) -> Result<Value, Failure> {
    let (index, pr) = std::thread::scope(|scope| {
        let pr = scope.spawn(|| scm::pr_status(root).ok().flatten());
        let index = scm::diff_index(root);
        (index, pr.join().ok().flatten())
    });
    let index = index?;
    let pr = pr.filter(|pr| pr.state == "open").map_or(
        Value::Null,
        |pr| json!({ "number": pr.number, "url": pr.url }),
    );
    Ok(json!({
        // With a detached HEAD this is the commit, and there is no branch to publish or push.
        "branch": index.branch.unwrap_or_default(),
        "detached": scm::head_detached(root),
        // The commit a client sends back as `expectedHead`; null before the first one.
        "head": index.head,
        "files": index.files.len(),
        "remote": index.remote.is_some(),
        // The name of the remote (`origin`), empty when the repository has none.
        "remoteName": index.remote.clone().unwrap_or_default(),
        "upstream": index.upstream.is_some(),
        "defaultBranch": index.default_branch.unwrap_or_default(),
        "ahead": index.ahead,
        "behind": index.behind,
        "aheadOfDefault": index.ahead_of_default,
        // The native app has no remote projects, so it can always generate.
        "canGenerate": true,
        "pr": pr,
    }))
}

/// What a commit action has already done under its command ID, so asking again after a later step
/// failed resumes there.
#[derive(Default)]
pub(crate) struct GitProgress {
    /// The branch the first try ran on (the short commit when detached): a retry stays on it.
    branch: Option<String>,
    commit: Option<String>,
    pushed: bool,
}

/// A Changes page action from the phone, as the desktop's Changes panel runs
/// it: staging, then committing what is staged, pushing and pull requests.
/// Replies `{}`, `{ message }` or `{ url }`.
/// `chosen` is the background model picked in Settings.
pub(crate) fn git_action(
    root: &Path,
    params: &Value,
    chosen: Option<(Kind, Option<String>)>,
    deny: &DenyList,
    progress: &mut GitProgress,
) -> Result<Value, Failure> {
    git_action_with(root, params, chosen, deny, progress, &create_pr_url)
}

/// How a pull request is opened; tests stand in for `gh`.
type OpenPr = dyn Fn(&Path, Option<crate::changes::TextHarness>) -> Result<String, String>;

fn git_action_with(
    root: &Path,
    params: &Value,
    chosen: Option<(Kind, Option<String>)>,
    deny: &DenyList,
    progress: &mut GitProgress,
    open_pr: &OpenPr,
) -> Result<Value, Failure> {
    git_action_inner(root, params, chosen, deny, progress, open_pr).map_err(|error| {
        // A refusal this module words as a code's text keeps its code.
        match monocode_core::mobile::policy::code_of_error(&error) {
            Some(code) => code.failure(),
            None => phone_error(error).into(),
        }
    })
}

/// The staged context without the files the deny-list hides, so a commit
/// message written for a remote device never reads or quotes them. Refused
/// with `path_denied` when nothing else is left.
fn without_denied(
    context: scm::StagedContext,
    deny: &DenyList,
) -> Result<scm::StagedContext, String> {
    let hidden = |path: &str| {
        let path = path.trim().trim_matches('"');
        // A rename shows as `a => b`, or `dir/{a => b}`: judge each side.
        let sides = path
            .split(" => ")
            .map(|side| side.trim_matches(['{', '}', ' ']));
        deny.is_denied_rel(path) || sides.into_iter().any(|side| deny.is_denied_rel(side))
    };
    let mut patch = String::new();
    let mut keep = true;
    for line in context.patch.split_inclusive('\n') {
        if let Some(header) = line.strip_prefix("diff --git ") {
            let header = header.trim_end();
            // `a/<old> b/<new>`: a path may hold " b/", so try every split.
            let denied = header.match_indices(" b/").any(|(at, _)| {
                hidden(header[..at].trim_start_matches("a/")) || hidden(&header[at + 3..])
            }) || hidden(header.trim_start_matches("a/"));
            keep = !denied;
        }
        if keep {
            patch.push_str(line);
        }
    }
    let mut summary = Vec::new();
    let (mut kept, mut dropped) = (0, 0);
    for line in context.summary.lines() {
        // Stat lines read ` path | 3 ++-`; untracked names stand alone.
        match line.split_once(" | ") {
            Some((path, _)) if hidden(path) => dropped += 1,
            None if line != "Untracked files:" && !line.contains(" changed") && hidden(line) => {
                dropped += 1
            }
            _ => {
                if line.contains(" | ") {
                    kept += 1;
                }
                summary.push(line);
            }
        }
    }
    if dropped > 0 && kept == 0 && patch.trim().is_empty() {
        return Err(Code::PathDenied.message().into());
    }
    Ok(scm::StagedContext {
        branch: context.branch,
        // The "N files changed" total would count the files left out.
        summary: summary
            .into_iter()
            .filter(|line| dropped == 0 || !line.contains(" changed"))
            .collect::<Vec<_>>()
            .join("\n"),
        patch,
    })
}

/// The phone has no ahead/behind re-check, so the desktop's "Checking..." would be a lie.
fn phone_error(error: String) -> String {
    if error == monocode_core::remote::MAY_STILL_RUN {
        "The operation may still be running on the host".into()
    } else {
        error
    }
}

fn git_action_inner(
    root: &Path,
    params: &Value,
    chosen: Option<(Kind, Option<String>)>,
    deny: &DenyList,
    progress: &mut GitProgress,
    open_pr: &OpenPr,
) -> Result<Value, String> {
    // The harness picked in the phone's composer writes the commit message and
    // pull request, as the desktop's panel uses its session's.
    let preferred = params["harness"]
        .as_str()
        .and_then(Kind::parse)
        .unwrap_or(Kind::Claude);
    let harness = || crate::changes::pick_text_harness(preferred, chosen.clone());
    let paths = params["paths"]
        .as_array()
        .map(|paths| paths.iter().filter_map(Value::as_str).collect::<Vec<_>>())
        .unwrap_or_default();
    // The React app recorded pushes and pull requests as inbox self-activity;
    // the native inbox has no such record yet, so that is skipped here.
    // Once the commit is made, HEAD is that commit: `still_at_commit` checks it instead.
    if progress.commit.is_none() {
        refuse_if_moved(root, params, progress)?;
    }
    match params["action"].as_str().unwrap_or_default() {
        "stage" => {
            for path in paths {
                scm::stage_file(root, path)?;
            }
            Ok(json!({}))
        }
        "unstage" => {
            for path in paths {
                scm::unstage_file(root, path)?;
            }
            Ok(json!({}))
        }
        "stageAll" => scm::stage_all(root).map(|()| json!({})),
        "unstageAll" => scm::unstage_all(root).map(|()| json!({})),
        "generate" => {
            let harness =
                harness().ok_or("No provider CLI is installed to write a commit message.")?;
            let message = crate::changes::generate_commit_message_with(
                harness,
                root.to_path_buf(),
                Arc::new(AtomicBool::new(false)),
                |context| without_denied(context, deny),
            )?;
            Ok(json!({ "message": message }))
        }
        "commit" => {
            let message = params["message"].as_str().unwrap_or_default();
            match &progress.commit {
                None => {
                    scm::commit(root, message, false)?;
                    let index = scm::diff_files(root).ok();
                    progress.branch = index.as_ref().and_then(|index| index.branch.clone());
                    progress.commit = Some(index.and_then(|index| index.head).unwrap_or_default());
                }
                Some(made) => still_at_commit(root, progress.branch.as_deref(), made)?,
            }
            let create_pr = params["createPr"] == true;
            if params["push"] != true && !create_pr {
                return Ok(json!({}));
            }
            if !progress.pushed {
                scm::push(root)?;
                progress.pushed = true;
            }
            if create_pr {
                Ok(json!({ "url": open_pr(root, harness())? }))
            } else {
                Ok(json!({}))
            }
        }
        "sync" => scm::sync(root).map(|()| json!({})),
        "pr" => {
            if scm::diff_index(root)?.ahead > 0 {
                scm::push(root)?;
            }
            Ok(json!({ "url": open_pr(root, harness())? }))
        }
        _ => Err("Unsupported git action".into()),
    }
}

/// Before anything runs. A client that confirmed an action against a branch or commit
/// (`expectedBranch`, `expectedHead`, as `project.git` reported them) is refused when either differs
/// now, and a retry of an action that commits or pushes is refused on another branch than its first
/// try, whether or not the client sends them.
fn refuse_if_moved(root: &Path, params: &Value, progress: &mut GitProgress) -> Result<(), String> {
    let leaves = matches!(params["action"].as_str(), Some("commit" | "sync" | "pr"));
    let branch = params["expectedBranch"].as_str();
    let head = params["expectedHead"].as_str();
    if !leaves && branch.is_none() && head.is_none() {
        return Ok(());
    }
    let index = scm::diff_files(root)?;
    let now = index.branch.as_deref();
    if branch.is_some_and(|branch| now != Some(branch))
        || head.is_some_and(|head| index.head.as_deref() != Some(head))
        || progress
            .branch
            .as_deref()
            .is_some_and(|first| now != Some(first))
    {
        return Err(Code::RepositoryChanged.message().into());
    }
    if leaves {
        progress.branch = index.branch;
    }
    Ok(())
}

/// Before resuming a commit's later steps (push, publish, pull request): the same branch is checked
/// out, it still ends at that commit and nothing new is staged. Else the push would carry something
/// else, or the new changes would look committed.
fn still_at_commit(root: &Path, branch: Option<&str>, made: &str) -> Result<(), String> {
    // The index reaches a remote project's host too.
    let index = scm::diff_files(root)?;
    let staged = index.files.iter().any(|file| file.staged);
    if staged || index.branch.as_deref() != branch || index.head.as_deref() != Some(made) {
        return Err(Code::CommitAlreadyMade.message().into());
    }
    Ok(())
}

/// createMobilePr: the Changes panel's generated title and body (or the
/// commits, when no provider can write them), then `gh pr create`.
fn create_pr_url(
    root: &Path,
    harness: Option<crate::changes::TextHarness>,
) -> Result<String, String> {
    crate::changes::create_pr_blocking(harness, root).map(|url| url.trim().to_string())
}

// ---------------------------------------------------------------------------
// Highlighting (mobileHighlight.ts)

/// Past this, highlighting at once would hold up the reply for too long;
/// larger files are highlighted in the background instead.
const MAX_HIGHLIGHT_BYTES: usize = 120_000;
/// Longer lines (minified bundles, say) stay plain, as in the desktop editor.
const MAX_LINE_LENGTH: usize = 1_000;
/// A background highlight works through the file this many bytes at a time,
/// publishing each chunk as it finishes.
const CHUNK_BYTES: usize = 100_000;
/// Lines highlighted up front to tell whether a large file has colours at all.
const PROBE_LINES: usize = 400;
/// Background highlights kept for phones to collect, oldest dropped first.
const MAX_JOBS: usize = 4;
const CACHE_ENTRIES: usize = 60;
const CACHE_BYTES: usize = 2_000_000;
/// The theme's plain foreground, which is all an unknown language gets.
const PLAIN: u32 = 0xD4D4D4;

/// A line as runs of one colour: (text, index into the palette).
type Runs = Vec<(String, usize)>;

/// A file's lines as runs of one colour, the colours sent once in `palette`.
#[derive(Clone, Debug, Default)]
struct Highlighted {
    palette: Vec<String>,
    lines: Vec<Runs>,
}
impl Highlighted {
    fn to_json(&self) -> Value {
        json!({
            "palette": self.palette,
            "lines": self.lines.iter().map(runs_json).collect::<Vec<_>>(),
        })
    }
}

fn runs_json(runs: &Runs) -> Value {
    Value::Array(
        runs.iter()
            .map(|(text, color)| json!([text, color]))
            .collect(),
    )
}

#[derive(Default)]
struct Palette {
    colors: Vec<String>,
    index: HashMap<u32, usize>,
}
impl Palette {
    fn index(&mut self, color: u32) -> usize {
        *self.index.entry(color).or_insert_with(|| {
            self.colors.push(format!("#{color:06X}"));
            self.colors.len() - 1
        })
    }
}

/// The extension `syntax::highlight` should treat a file as, or None to leave
/// it plain (languageForFile).
fn language_for(path: &str) -> Option<String> {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_lowercase();
    let by_name = match name.as_str() {
        "makefile" | "gnumakefile" => Some("makefile"),
        "gemfile" | "rakefile" => Some("rb"),
        "dockerfile" => Some("Dockerfile"),
        _ => None,
    };
    if let Some(language) = by_name {
        return Some(language.into());
    }
    let (_, extension) = name.rsplit_once('.')?;
    match extension {
        // `syntax::highlight` reads these as JavaScript; they are prose.
        "" | "txt" | "text" | "plaintext" | "log" => None,
        "zsh" => Some("sh".into()),
        "lock" => Some("json".into()),
        other => Some(other.into()),
    }
}

/// Lines (split on `\n`, as the phone and the diff split them) as runs, or
/// None when highlighting fails. The highlighter carries the grammar's state,
/// so a document fed in pieces colours as it would whole. Long lines are
/// skipped, so they cost nothing, and come back as one plain run.
fn highlight_lines(
    highlighter: &mut LineHighlighter,
    lines: &[&str],
    palette: &mut Palette,
) -> Option<Vec<Runs>> {
    let long = |line: &str| line.len() > MAX_LINE_LENGTH;
    let mut document = Vec::with_capacity(lines.len());
    for line in lines {
        document.push(highlighter.line(if long(line) { "" } else { line }).ok()?);
    }
    let mut out = Vec::with_capacity(lines.len());
    for (number, line) in lines.iter().enumerate() {
        let mut runs: Runs = Vec::new();
        let mut push = |text: &str, color: u32, palette: &mut Palette| {
            if text.is_empty() {
                return;
            }
            let color = palette.index(color);
            match runs.last_mut() {
                Some(last) if last.1 == color => last.0.push_str(text),
                _ => runs.push((text.to_string(), color)),
            }
        };
        let spans = document.get(number).filter(|_| !long(line));
        let mut offset = 0;
        for span in spans.into_iter().flatten() {
            let (start, end) = (
                span.range.start.min(line.len()),
                span.range.end.min(line.len()),
            );
            if start < offset || !line.is_char_boundary(start) || !line.is_char_boundary(end) {
                continue;
            }
            push(&line[offset..start], PLAIN, palette);
            push(&line[start..end], span.color, palette);
            offset = end;
        }
        push(&line[offset..], PLAIN, palette);
        out.push(runs);
    }
    Some(out)
}

fn colourful(palette: &Palette) -> bool {
    palette.index.keys().any(|color| *color != PLAIN)
}

type HighlightCache = VecDeque<(String, Option<Arc<Highlighted>>)>;
static CACHE: LazyLock<Mutex<HighlightCache>> = LazyLock::new(Default::default);

/// A file highlighted whole for the phone's viewer, or None when it is too
/// large, in a language the desktop doesn't colour, or highlighting fails.
/// Recent results are kept, since the phone asks for the same files again.
fn highlight_file(path: &str, text: &str) -> Option<Arc<Highlighted>> {
    let language = language_for(path)?;
    if text.len() > MAX_HIGHLIGHT_BYTES {
        return None;
    }
    let key = format!("{language}\0{text}");
    {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = cache.iter().position(|(cached, _)| *cached == key) {
            let entry = cache.remove(at)?;
            let value = entry.1.clone();
            cache.push_back(entry);
            return value;
        }
    }
    let mut palette = Palette::default();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut highlighter = LineHighlighter::new(Some(&language), None);
    let value = highlight_lines(&mut highlighter, &lines, &mut palette)
        .filter(|_| colourful(&palette))
        .map(|lines| {
            Arc::new(Highlighted {
                palette: palette.colors,
                lines,
            })
        });
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.push_back((key, value.clone()));
    while cache.len() > CACHE_ENTRIES
        || cache.iter().map(|(key, _)| key.len()).sum::<usize>() > CACHE_BYTES
    {
        if cache.pop_front().is_none() {
            break;
        }
    }
    value
}

/// A diff's lines' syntax colours, for the phone's diff sheet: both versions
/// highlighted whole, each line taking its colours from its side (removed
/// lines from the old version, the rest from the new), in one palette. Only
/// runs that spell the line out exactly are kept. None when neither side
/// could be highlighted.
fn highlight_diff(
    path: &str,
    original: &str,
    current: &str,
    lines: &[Line],
) -> Option<(Vec<String>, Vec<Option<Runs>>)> {
    let before = highlight_file(path, original);
    let after = highlight_file(path, current);
    if before.is_none() && after.is_none() {
        return None;
    }
    let mut palette = after
        .as_ref()
        .map(|after| after.palette.clone())
        .unwrap_or_default();
    let remap: Vec<usize> = before
        .iter()
        .flat_map(|before| before.palette.iter())
        .map(|color| {
            palette
                .iter()
                .position(|known| known == color)
                .unwrap_or_else(|| {
                    palette.push(color.clone());
                    palette.len() - 1
                })
        })
        .collect();
    let line_at = |side: &Option<Arc<Highlighted>>, number: Option<u32>| {
        let index = (number? as usize).checked_sub(1)?;
        side.as_ref()?.lines.get(index).cloned()
    };
    let runs = lines
        .iter()
        .map(|line| {
            let from_before =
                line.kind == LineKind::Del || (line.kind == LineKind::Context && after.is_none());
            let runs = match line.kind {
                LineKind::Hunk => None,
                _ if from_before => line_at(&before, line.old_number).map(|runs| {
                    runs.into_iter()
                        .map(|(text, color)| (text, remap.get(color).copied().unwrap_or(0)))
                        .collect()
                }),
                _ => line_at(&after, line.new_number),
            }?;
            let spelled: String = runs.iter().map(|(text, _)| text.as_str()).collect();
            (spelled == line.text).then_some(runs)
        })
        .collect();
    Some((palette, runs))
}

/// Who a highlight job belongs to: the device that read the file and the
/// project it is in. Another device, or a device that no longer selects the
/// project, cannot collect the colours of its text (security finding M3).
#[derive(Clone, Default)]
pub(crate) struct JobOwner {
    pub device: String,
    pub project: String,
}

#[derive(Default)]
struct Job {
    owner: JobOwner,
    palette: Vec<String>,
    lines: Vec<Runs>,
    done: bool,
}

#[derive(Default)]
struct Jobs {
    next: u64,
    order: VecDeque<String>,
    jobs: HashMap<String, Job>,
}

static JOBS: LazyLock<Mutex<Jobs>> = LazyLock::new(Default::default);

fn jobs() -> std::sync::MutexGuard<'static, Jobs> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts highlighting a file too large to highlight at once on its own
/// thread, a chunk at a time, for the phone to collect with `file_highlight`.
/// None for a file without colours (judged by its first lines).
fn highlight_in_background(path: &str, text: String, owner: &JobOwner) -> Option<String> {
    let language = language_for(path)?;
    let mut probe = Palette::default();
    let head: Vec<&str> = text.split('\n').take(PROBE_LINES).collect();
    highlight_lines(
        &mut LineHighlighter::new(Some(&language), None),
        &head,
        &mut probe,
    )?;
    if !colourful(&probe) {
        return None;
    }
    let id = {
        let mut jobs = jobs();
        jobs.next += 1;
        let id = jobs.next.to_string();
        jobs.jobs.insert(
            id.clone(),
            Job {
                owner: owner.clone(),
                ..Job::default()
            },
        );
        jobs.order.push_back(id.clone());
        while jobs.order.len() > MAX_JOBS {
            if let Some(oldest) = jobs.order.pop_front() {
                jobs.jobs.remove(&oldest);
            }
        }
        id
    };
    let job = id.clone();
    let spawned = std::thread::Builder::new()
        .name("mobile-highlight".into())
        .spawn(move || {
            let mut palette = Palette::default();
            // One highlighter for the whole file: a comment or string that
            // spans a chunk boundary keeps its colour.
            let mut highlighter = LineHighlighter::new(Some(&language), None);
            let lines: Vec<&str> = text.split('\n').collect();
            let mut start = 0;
            while start < lines.len() {
                // A phone that stopped asking: the job was dropped, so stop.
                if !jobs().jobs.contains_key(&job) {
                    return;
                }
                let mut end = start;
                let mut bytes = 0;
                while end < lines.len() && (end == start || bytes + lines[end].len() < CHUNK_BYTES)
                {
                    bytes += lines[end].len() + 1;
                    end += 1;
                }
                // What was highlighted stays; the rest of the file stays plain.
                let Some(chunk) =
                    highlight_lines(&mut highlighter, &lines[start..end], &mut palette)
                else {
                    break;
                };
                let mut jobs = jobs();
                let Some(entry) = jobs.jobs.get_mut(&job) else {
                    return;
                };
                entry.palette.clone_from(&palette.colors);
                entry.lines.extend(chunk);
                start = end;
            }
            if let Some(entry) = jobs().jobs.get_mut(&job) {
                entry.done = true;
            }
        });
    if spawned.is_err() {
        jobs().jobs.remove(&id);
        return None;
    }
    Some(id)
}

/// A background highlight's palette and the lines finished from `from` on.
/// Only the device that opened the file, while it still selects the file's
/// project, may collect it; any other caller gets `not_selected`.
pub(crate) fn file_highlight(
    job: &str,
    from: usize,
    device: &DeviceContext,
) -> Result<Value, Failure> {
    let jobs = jobs();
    let Some(job) = jobs.jobs.get(job) else {
        return Ok(json!({ "palette": [], "lines": [], "done": true }));
    };
    let selected = device
        .projects
        .as_ref()
        .is_none_or(|list| list.contains(&job.owner.project));
    if job.owner.device != device.id || !selected {
        return Err(Code::NotSelected.failure());
    }
    let lines: Vec<Value> = job.lines.iter().skip(from).map(runs_json).collect();
    Ok(json!({ "palette": job.palette, "lines": lines, "done": job.done }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_is_not_told_the_host_is_being_checked() {
        let text = phone_error(monocode_core::remote::MAY_STILL_RUN.into());
        assert_eq!(text, "The operation may still be running on the host");
        assert!(!text.contains("Checking"));
        assert_eq!(phone_error("rejected".into()), "rejected");
    }
    use std::process::Command;

    struct Temp(PathBuf);
    impl Temp {
        fn new(label: &str) -> Self {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "monocode-mobile-{label}-{}-{stamp}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn run_git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A repository on `main` with one commit, and a staged change.
    fn staged_repo(label: &str) -> Temp {
        let dir = Temp::new(label);
        let root = &dir.0;
        run_git(root, &["init", "-q"]);
        run_git(root, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "t@example.com"),
            ("commit.gpgsign", "false"),
        ] {
            run_git(root, &["config", key, value]);
        }
        std::fs::write(root.join("a.txt"), "one\n").unwrap();
        run_git(root, &["add", "a.txt"]);
        run_git(root, &["commit", "-qm", "init"]);
        std::fs::write(root.join("a.txt"), "two\n").unwrap();
        run_git(root, &["add", "a.txt"]);
        dir
    }

    #[test]
    fn a_detached_head_is_reported() {
        let dir = staged_repo("detached");
        let on_branch = git(&dir.0).unwrap();
        assert_eq!(on_branch["detached"], false);
        assert_eq!(on_branch["branch"], "main");
        run_git(&dir.0, &["checkout", "-q", "--detach"]);
        assert_eq!(git(&dir.0).unwrap()["detached"], true);
    }

    /// The commit was made and the push failed: asking again never commits again, and refuses
    /// when the retry would push or leave out something else.
    #[test]
    fn a_retry_after_a_failed_push_does_not_commit_again() {
        let dir = staged_repo("resume");
        let root = &dir.0;
        let missing = root.join("missing.git");
        run_git(
            root,
            &["remote", "add", "origin", &missing.to_string_lossy()],
        );
        let status = git(root).unwrap();
        let params = json!({
            "action": "commit",
            "message": "change",
            "push": true,
            "expectedBranch": status["branch"],
            "expectedHead": status["head"],
        });
        let mut progress = GitProgress::default();
        let run = |progress: &mut GitProgress| {
            git_action(root, &params, None, &DenyList::default(), progress)
        };
        run(&mut progress).unwrap_err();
        let head = || scm::diff_files(root).unwrap().head.unwrap();
        let made = head();
        // Asked again, HEAD is this command's own commit: the push is tried, not refused.
        let failed = run(&mut progress).unwrap_err();
        assert!(
            !failed.error.contains("repository changed"),
            "{}",
            failed.error
        );
        assert_eq!(head(), made);

        std::fs::write(root.join("b.txt"), "new\n").unwrap();
        run_git(root, &["add", "b.txt"]);
        let refused = run(&mut progress).unwrap_err();
        assert!(refused.error.contains("already made"), "{}", refused.error);
        assert_eq!(head(), made);

        run_git(root, &["reset", "-q", "b.txt"]);
        run_git(root, &["commit", "-qm", "elsewhere", "--allow-empty"]);
        let refused = run(&mut progress).unwrap_err();
        assert!(refused.error.contains("already made"), "{}", refused.error);
    }

    #[test]
    fn an_action_confirmed_against_another_branch_or_head_does_nothing() {
        let dir = staged_repo("expected");
        let root = &dir.0;
        let status = git(root).unwrap();
        let (branch, head) = (status["branch"].clone(), status["head"].clone());
        assert_eq!(head, scm::diff_files(root).unwrap().head.unwrap());
        let run = |params: Value| {
            git_action(
                root,
                &params,
                None,
                &DenyList::default(),
                &mut GitProgress::default(),
            )
        };
        let commit = |expected: Value| {
            let mut params = json!({ "action": "commit", "message": "change" });
            for (key, value) in expected.as_object().unwrap() {
                params[key] = value.clone();
            }
            run(params)
        };

        // Another branch at the same commit.
        run_git(root, &["checkout", "-q", "-b", "other"]);
        let refused =
            commit(json!({ "expectedBranch": branch, "expectedHead": head })).unwrap_err();
        assert!(
            refused.error.contains("repository changed"),
            "{}",
            refused.error
        );
        // The same branch, amended.
        run_git(root, &["checkout", "-q", "main"]);
        run_git(root, &["commit", "-q", "--amend", "-m", "amended"]);
        std::fs::write(root.join("a.txt"), "three\n").unwrap();
        run_git(root, &["add", "a.txt"]);
        let amended = git(root).unwrap()["head"].clone();
        let refused =
            commit(json!({ "expectedBranch": branch, "expectedHead": head })).unwrap_err();
        assert!(
            refused.error.contains("repository changed"),
            "{}",
            refused.error
        );
        assert_eq!(git(root).unwrap()["head"], amended, "nothing was committed");

        // An old client sends neither.
        commit(json!({})).unwrap();
        assert_ne!(git(root).unwrap()["head"], amended);
    }

    /// `staged_repo` with a bare `origin` next to it that does not exist yet.
    fn without_remote(label: &str) -> (Temp, PathBuf) {
        let dir = staged_repo(label);
        let remote = dir.0.join(".git").join("test-remote.git");
        run_git(
            &dir.0,
            &["remote", "add", "origin", &remote.to_string_lossy()],
        );
        (dir, remote)
    }

    fn make_remote(remote: &Path) {
        std::fs::create_dir_all(remote).unwrap();
        run_git(remote, &["init", "-q", "--bare"]);
        run_git(remote, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    }

    fn run(root: &Path, params: &Value, progress: &mut GitProgress) -> Result<Value, Failure> {
        git_action(root, params, None, &DenyList::default(), progress)
    }

    fn code(result: Result<Value, Failure>) -> Option<String> {
        result.unwrap_err().code
    }

    /// The same commit on another branch, or on none, is not where the commit was made.
    #[test]
    fn a_retry_does_not_push_another_branch_at_the_same_commit() {
        let (dir, remote) = without_remote("same-sha");
        let root = &dir.0;
        let params = json!({ "action": "commit", "message": "change", "push": true });
        let mut progress = GitProgress::default();
        run(root, &params, &mut progress).unwrap_err();
        make_remote(&remote);
        for checkout in [["-b", "other"].as_slice(), &["--detach"]] {
            run_git(root, &[&["checkout", "-q"], checkout].concat());
            let refused = run(root, &params, &mut progress);
            assert_eq!(code(refused).as_deref(), Some("commit_already_made"));
        }
        assert!(
            scm::head_detached(root),
            "nothing checked out another branch for us"
        );
        let refs = Command::new("git")
            .current_dir(&remote)
            .args(["for-each-ref"])
            .output()
            .unwrap();
        assert!(refs.stdout.is_empty(), "nothing was pushed");
        run_git(root, &["checkout", "-q", "main"]);
        assert_eq!(run(root, &params, &mut progress).unwrap(), json!({}));
    }

    #[test]
    fn a_retried_sync_or_pr_stays_on_its_first_branch() {
        for action in ["sync", "pr"] {
            let (dir, remote) = without_remote(&format!("first-branch-{action}"));
            let root = &dir.0;
            run_git(root, &["commit", "-qm", "change"]);
            let params = json!({ "action": action });
            let mut progress = GitProgress::default();
            let open = |_: &Path, _| Err("no pull request".to_string());
            let mut act = || {
                git_action_with(
                    root,
                    &params,
                    None,
                    &DenyList::default(),
                    &mut progress,
                    &open,
                )
            };
            act().unwrap_err();
            make_remote(&remote);
            run_git(root, &["checkout", "-q", "-b", "other"]);
            assert_eq!(
                code(act()).as_deref(),
                Some("repository_changed"),
                "{action}"
            );
        }
    }

    #[test]
    fn a_retry_resumes_at_the_pull_request_without_committing_or_pushing_again() {
        let (dir, remote) = without_remote("resume-pr");
        let root = &dir.0;
        make_remote(&remote);
        let params = json!({ "action": "commit", "message": "change", "createPr": true });
        let mut progress = GitProgress::default();
        let fails = |_: &Path, _| Err("no pull request".to_string());
        git_action_with(
            root,
            &params,
            None,
            &DenyList::default(),
            &mut progress,
            &fails,
        )
        .unwrap_err();
        let made = scm::diff_files(root).unwrap().head;
        // A second push would fail now.
        std::fs::remove_dir_all(&remote).unwrap();
        let opens = |_: &Path, _| Ok("https://example.test/pr/1".to_string());
        let done = git_action_with(
            root,
            &params,
            None,
            &DenyList::default(),
            &mut progress,
            &opens,
        );
        assert_eq!(done.unwrap()["url"], "https://example.test/pr/1");
        assert_eq!(scm::diff_files(root).unwrap().head, made);
    }

    /// The pull moved HEAD and the push failed: a client that confirmed the old commit is asked
    /// again, one that confirmed nothing finishes the push.
    #[test]
    fn a_sync_that_fails_halfway() {
        let (dir, remote) = without_remote("half-sync");
        let root = &dir.0;
        make_remote(&remote);
        run_git(root, &["commit", "-qm", "change"]);
        run_git(root, &["push", "-qu", "origin", "main"]);
        let other = Temp::new("half-sync-other");
        run_git(&other.0, &["clone", "-q", &remote.to_string_lossy(), "."]);
        run_git(&other.0, &["commit", "-qm", "theirs", "--allow-empty"]);
        run_git(&other.0, &["push", "-q"]);
        let missing = root.join(".git").join("no-such-remote.git");
        run_git(
            root,
            &[
                "config",
                "remote.origin.pushurl",
                &missing.to_string_lossy(),
            ],
        );
        let before = scm::diff_files(root).unwrap().head;
        let confirmed =
            json!({ "action": "sync", "expectedBranch": "main", "expectedHead": before });
        let (mut checked, mut unchecked) = (GitProgress::default(), GitProgress::default());
        run(root, &confirmed, &mut checked).unwrap_err();
        assert_ne!(scm::diff_files(root).unwrap().head, before, "the pull ran");
        let refused = run(root, &confirmed, &mut checked);
        assert_eq!(code(refused).as_deref(), Some("repository_changed"));

        let params = json!({ "action": "sync" });
        run(root, &params, &mut unchecked).unwrap_err();
        run_git(root, &["config", "--unset", "remote.origin.pushurl"]);
        assert_eq!(run(root, &params, &mut unchecked).unwrap(), json!({}));
    }

    /// Clients without the code read how these begin, and the PWA falls back to it.
    #[test]
    fn the_refusals_keep_their_codes_and_first_words() {
        for (refusal, key, start) in [
            (
                Code::RepositoryChanged,
                "repository_changed",
                "The repository changed",
            ),
            (
                Code::CommitAlreadyMade,
                "commit_already_made",
                "The commit was already made",
            ),
        ] {
            assert_eq!(refusal.as_str(), key);
            assert!(
                refusal.message().starts_with(start),
                "{}",
                refusal.message()
            );
        }
    }

    fn reconstructs(runs: &Runs, line: &str) -> bool {
        runs.iter()
            .map(|(text, _)| text.as_str())
            .collect::<String>()
            == line
    }

    #[test]
    fn inside_root_refuses_paths_that_leave_the_project() {
        let dir = Temp::new("inside-root");
        let project = dir.0.join("project");
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::write(project.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.0.join("secret"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.0.join("secret"), project.join("link")).unwrap();

        assert!(inside_root(&project, "src/main.rs").is_ok());
        assert!(inside_root(&project, "").is_ok());
        assert!(inside_root(&project, "../secret").is_err());
        assert!(inside_root(&project, "src/../../secret").is_err());
        assert!(inside_root(&project, &dir.0.join("secret").to_string_lossy()).is_err());
        #[cfg(unix)]
        assert!(inside_root(&project, "link").is_err());
        assert!(
            file(
                &project,
                "../secret",
                &DenyList::default(),
                &JobOwner::default()
            )
            .is_err()
        );
    }

    #[test]
    fn existing_worktrees_are_listed_and_resolve_to_their_own_root() {
        let dir = Temp::new("worktree-parity");
        let root = &dir.0;
        run_git(root, &["init", "-q"]);
        run_git(root, &["commit", "--allow-empty", "-qm", "init"]);
        let linked = root.join("linked");
        run_git(
            root,
            &[
                "worktree",
                "add",
                "-b",
                "feature/mobile",
                linked.to_str().unwrap(),
            ],
        );
        let result = worktrees(root).unwrap();
        assert_eq!(
            result["worktrees"],
            json!([{ "path": linked, "name": "feature/mobile" }])
        );
        assert_eq!(resolve_root(root, linked.to_str()).unwrap(), linked);
        let mut branches = HashMap::new();
        super::super::catalog::checkout_branch(root.to_str().unwrap(), &mut branches);
        assert_eq!(
            super::super::catalog::checkout_branch(linked.to_str().unwrap(), &mut branches),
            "feature/mobile"
        );
        std::fs::remove_dir_all(&linked).unwrap();
        assert_eq!(worktrees(root).unwrap()["worktrees"], json!([]));
        assert!(resolve_root(root, linked.to_str()).is_err());
    }

    #[test]
    fn a_repository_lists_its_files_changes_and_shortened_paths() {
        let dir = Temp::new("repo");
        let root = &dir.0;
        run_git(root, &["init", "-q"]);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/app.rs"),
            "fn main() {\n    let a = 1;\n    println!(\"{a}\");\n}\n",
        )
        .unwrap();
        std::fs::write(root.join("notes.txt"), "hello\n").unwrap();
        run_git(root, &["add", "-A"]);
        run_git(root, &["commit", "-q", "-m", "init"]);

        let listing = files(root, "", &DenyList::default()).unwrap();
        let entries = listing["entries"].as_array().unwrap();
        assert!(entries.iter().all(|entry| entry["name"] != ".git"));
        assert_eq!(entries[0]["name"], "src");
        assert_eq!(entries[0]["isDir"], true);
        assert!(entries.iter().any(|entry| entry["name"] == "notes.txt"
            && entry["isDir"] == false
            && entry["ignored"] == false));

        std::fs::write(
            root.join("src/app.rs"),
            "fn main() {\n    let a = 2;\n    println!(\"{a}\");\n}\n",
        )
        .unwrap();
        let reply = changes(root, Some("/wt"), &DenyList::default()).unwrap();
        assert_eq!(reply["worktreePath"], "/wt");
        let changed = &reply["files"][0];
        assert_eq!(changed["relative"], "src/app.rs");
        assert_eq!(changed["status"], "modified");
        assert_eq!(changed["unstaged"], true);
        let lines = changed["lines"].as_array().unwrap();
        let kinds: Vec<&str> = lines
            .iter()
            .map(|line| line["kind"].as_str().unwrap())
            .collect();
        assert!(kinds.contains(&"add") && kinds.contains(&"del") && kinds.contains(&"context"));
        let del = lines.iter().find(|line| line["kind"] == "del").unwrap();
        assert_eq!(del["text"], "    let a = 1;");
        assert_eq!(del["oldNumber"], 2);
        assert_eq!(del["newNumber"], Value::Null);
        assert!(changed["palette"].as_array().is_some_and(|p| !p.is_empty()));
        for line in lines.iter().filter(|line| line.get("runs").is_some()) {
            let spelled: String = line["runs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|run| run[0].as_str().unwrap())
                .collect();
            assert_eq!(spelled, line["text"].as_str().unwrap());
        }

        let read = file(root, "app.rs:2", &DenyList::default(), &JobOwner::default()).unwrap();
        assert_eq!(read["path"], "src/app.rs");
        assert_eq!(read["truncated"], false);
        assert!(read["highlighted"]["lines"].is_array());
        let plain = file(
            root,
            "notes.txt",
            &DenyList::default(),
            &JobOwner::default(),
        )
        .unwrap();
        assert!(plain.get("highlighted").is_none() && plain.get("highlightJob").is_none());

        let found = search(root, "app", &DenyList::default()).unwrap();
        assert_eq!(found["results"][0]["path"], "src/app.rs");
        assert_eq!(found["results"][0]["name"], "app.rs");
        assert_eq!(
            search(root, "  ", &DenyList::default()).unwrap()["results"],
            json!([])
        );

        let status = git(root).unwrap();
        assert_eq!(status["files"], 1);
        assert_eq!(status["remote"], false);
        assert_eq!(status["remoteName"], "");
        assert_eq!(status["canGenerate"], true);
        run_git(
            root,
            &["remote", "add", "origin", "https://example.test/repo.git"],
        );
        let status = git(root).unwrap();
        assert_eq!(status["remote"], true);
        assert_eq!(status["remoteName"], "origin");

        git_action(
            root,
            &json!({ "action": "stageAll" }),
            None,
            &DenyList::default(),
            &mut GitProgress::default(),
        )
        .unwrap();
        assert_eq!(
            changes(root, None, &DenyList::default()).unwrap()["files"][0]["staged"],
            true
        );
        assert!(
            git_action(
                root,
                &json!({ "action": "nope" }),
                None,
                &DenyList::default(),
                &mut GitProgress::default()
            )
            .is_err()
        );
        assert!(resolve_root(root, Some("/not/a/worktree")).is_err());
        assert_eq!(worktrees(root).unwrap()["worktrees"], json!([]));
    }

    #[test]
    fn a_file_highlighted_in_pieces_colours_as_it_does_whole() {
        // The comment opens in the first piece and closes in the second.
        let text = "/* opens here\nstill a comment\n*/ const x = 1;\nlet y = \"s\";";
        let lines: Vec<&str> = text.split('\n').collect();
        let mut palette = Palette::default();
        let whole = highlight_lines(
            &mut LineHighlighter::new(Some("js"), None),
            &lines,
            &mut palette,
        )
        .unwrap();
        let mut highlighter = LineHighlighter::new(Some("js"), None);
        let mut pieces = highlight_lines(&mut highlighter, &lines[..1], &mut palette).unwrap();
        pieces.extend(highlight_lines(&mut highlighter, &lines[1..], &mut palette).unwrap());
        assert_eq!(pieces, whole);
        let comment = whole[0][0].1;
        assert_eq!(whole[1], vec![("still a comment".to_string(), comment)]);
    }

    #[test]
    fn highlight_runs_spell_out_each_line() {
        let long = format!("let x = \"{}\";", "a".repeat(2_000));
        let text = format!(
            "/* a comment\n spanning */\r\nconst s = \"héllo\"; // ünïcode\n\n{long}\nfunction f() {{ return 1; }}"
        );
        let highlighted = highlight_file("x.ts", &text).unwrap();
        let lines: Vec<&str> = text.split('\n').collect();
        assert_eq!(highlighted.lines.len(), lines.len());
        for (runs, line) in highlighted.lines.iter().zip(&lines) {
            assert!(reconstructs(runs, line), "{runs:?} vs {line:?}");
            assert!(
                runs.iter()
                    .all(|(_, color)| *color < highlighted.palette.len())
            );
        }
        assert_eq!(highlighted.lines[4].len(), 1, "long lines stay plain");
        assert!(
            highlighted
                .palette
                .iter()
                .all(|c| c.len() == 7 && c.starts_with('#'))
        );
        assert!(highlight_file("notes.txt", "hello").is_none());
        assert!(highlight_file("LICENSE", "hello").is_none());
    }

    #[test]
    fn large_files_highlight_in_the_background() {
        let text = "fn main() { let s = \"x\"; }\n".repeat(8_000);
        assert!(text.len() > MAX_HIGHLIGHT_BYTES);
        let owner = job_owner("d1", "p1");
        let me = device_of("d1", None);
        let job = highlight_in_background("big.rs", text.clone(), &owner).unwrap();
        let started = std::time::Instant::now();
        let mut progress = file_highlight(&job, 0, &me).unwrap();
        while progress["done"] != true && started.elapsed().as_secs() < 60 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            progress = file_highlight(&job, 0, &me).unwrap();
        }
        assert_eq!(progress["done"], true);
        let lines = progress["lines"].as_array().unwrap();
        assert_eq!(lines.len(), text.split('\n').count());
        let first: String = lines[0]
            .as_array()
            .unwrap()
            .iter()
            .map(|run| run[0].as_str().unwrap())
            .collect();
        assert_eq!(first, "fn main() { let s = \"x\"; }");
        assert_eq!(
            file_highlight(&job, lines.len(), &me).unwrap()["lines"],
            json!([])
        );
        assert_eq!(file_highlight("missing", 0, &me).unwrap()["done"], true);
    }

    #[test]
    fn generate_never_feeds_denied_files_to_the_provider() {
        let deny = DenyList::default();
        let context = scm::StagedContext {
            branch: Some("main".into()),
            summary: " .env | 1 +\n src/lib.rs | 2 +-\n 2 files changed, 2 insertions(+), 1 deletion(-)"
                .into(),
            patch: "diff --git a/.env b/.env\n+TOKEN=hunter2\ndiff --git a/src/lib.rs b/src/lib.rs\n+let a = 1;\n"
                .into(),
        };
        let trimmed = without_denied(context, &deny).unwrap();
        assert!(!trimmed.patch.contains("hunter2") && !trimmed.patch.contains(".env"));
        assert!(trimmed.patch.contains("let a = 1;"));
        assert!(!trimmed.summary.contains(".env") && !trimmed.summary.contains("2 files changed"));
        assert!(trimmed.summary.contains("src/lib.rs"));
        // Only a denied file staged: refused with the path_denied text.
        let only = scm::StagedContext {
            branch: None,
            summary: " .env | 1 +\n 1 file changed, 1 insertion(+)".into(),
            patch: "diff --git a/.env b/.env\n+TOKEN=hunter2\n".into(),
        };
        let error = without_denied(only, &deny).unwrap_err();
        assert_eq!(
            monocode_core::mobile::policy::code_of_error(&error),
            Some(Code::PathDenied)
        );
        // Nothing denied: untouched.
        let plain = scm::StagedContext {
            branch: None,
            summary: " a.rs | 1 +\n 1 file changed, 1 insertion(+)".into(),
            patch: "diff --git a/a.rs b/a.rs\n+x\n".into(),
        };
        let same = without_denied(plain, &deny).unwrap();
        assert!(same.patch.contains("+x") && same.summary.contains("1 file changed"));
    }

    fn job_owner(device: &str, project: &str) -> JobOwner {
        JobOwner {
            device: device.into(),
            project: project.into(),
        }
    }

    fn device_of(id: &str, projects: Option<Vec<String>>) -> DeviceContext {
        DeviceContext {
            id: id.into(),
            kind: monocode_core::mobile::policy::DeviceKind::Phone,
            permission: monocode_core::mobile::policy::Permission::Control,
            projects,
            monos: None,
        }
    }

    #[test]
    fn a_highlight_job_answers_only_its_own_device_and_project() {
        let text = "fn main() { let s = \"x\"; }\n".repeat(8_000);
        let job = highlight_in_background("big.rs", text, &job_owner("d1", "p1")).unwrap();
        assert!(file_highlight(&job, 0, &device_of("d1", None)).is_ok());
        assert!(file_highlight(&job, 0, &device_of("d1", Some(vec!["p1".into()]))).is_ok());
        // Another device, with or without a selection.
        for other in [
            device_of("d2", None),
            device_of("d2", Some(vec!["p1".into()])),
        ] {
            assert_eq!(
                file_highlight(&job, 0, &other).unwrap_err(),
                Code::NotSelected.failure()
            );
        }
        // The same device after narrowing away the job's project.
        assert_eq!(
            file_highlight(&job, 0, &device_of("d1", Some(vec!["p2".into()]))).unwrap_err(),
            Code::NotSelected.failure()
        );
    }

    #[test]
    fn locations_are_stripped_from_references() {
        assert_eq!(strip_location("src/app.ts:12"), "src/app.ts");
        assert_eq!(strip_location("src/app.ts:12:3"), "src/app.ts");
        assert_eq!(strip_location("src/app.ts#L4-L9"), "src/app.ts");
        assert_eq!(strip_location("src/app.ts"), "src/app.ts");
    }

    /// A repository with sensitive files tracked, changed and untracked.
    fn sensitive_repo(label: &str) -> Temp {
        let dir = Temp::new(label);
        let root = &dir.0;
        run_git(root, &["init", "-q"]);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/app.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join(".env"), "TOKEN=one\n").unwrap();
        std::fs::write(root.join(".env.example"), "TOKEN=\n").unwrap();
        std::fs::write(root.join("server.key"), "key-one\n").unwrap();
        std::fs::write(root.join("notes.txt"), "hello\n").unwrap();
        run_git(root, &["add", "-A"]);
        run_git(root, &["commit", "-q", "-m", "init"]);
        dir
    }

    #[test]
    fn file_refuses_sensitive_files_and_keeps_the_rest() {
        let dir = sensitive_repo("deny-file");
        let root = &dir.0;
        let deny = DenyList::default();
        let hidden = Code::PathDenied.failure();
        for path in [
            ".env",
            ".ENV",
            "./.env",
            "server.key",
            ".git/config",
            "src/../.env",
        ] {
            assert_eq!(
                file(root, path, &deny, &JobOwner::default()).unwrap_err(),
                hidden,
                "{path}"
            );
        }
        // Not rescued by the transcript-style lookup either.
        assert_eq!(
            file(root, "x/.env:3", &deny, &JobOwner::default()).unwrap_err(),
            hidden
        );
        assert!(file(root, ".env.example", &deny, &JobOwner::default()).is_ok());
        assert!(file(root, "notes.txt", &deny, &JobOwner::default()).is_ok());
        let extra = DenyList::new(&["notes.*".to_string()]);
        assert_eq!(
            file(root, "notes.txt", &extra, &JobOwner::default()).unwrap_err(),
            hidden
        );
    }

    #[cfg(unix)]
    #[test]
    fn file_refuses_a_symlink_to_a_sensitive_file() {
        let dir = sensitive_repo("deny-link");
        let root = &dir.0;
        std::os::unix::fs::symlink(root.join(".env"), root.join("plain.txt")).unwrap();
        let outside = Temp::new("deny-outside");
        std::fs::write(outside.0.join("id_rsa"), "x").unwrap();
        std::os::unix::fs::symlink(outside.0.join("id_rsa"), root.join("link.txt")).unwrap();
        let deny = DenyList::default();
        for path in ["plain.txt", "link.txt"] {
            assert_eq!(
                file(root, path, &deny, &JobOwner::default()).unwrap_err(),
                Code::PathDenied.failure()
            );
        }
        let listing = files(root, "", &deny).unwrap();
        let names: Vec<&str> = listing["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap())
            .collect();
        assert!(!names.contains(&"plain.txt") && !names.contains(&"link.txt"));
    }

    #[test]
    fn files_hides_sensitive_entries_and_refuses_sensitive_folders() {
        let dir = sensitive_repo("deny-files");
        let root = &dir.0;
        std::fs::create_dir_all(root.join(".ssh")).unwrap();
        std::fs::write(root.join(".ssh/config"), "x").unwrap();
        std::fs::create_dir_all(root.join("src/.aws")).unwrap();
        let deny = DenyList::default();
        let listing = files(root, "", &deny).unwrap();
        let names: Vec<&str> = listing["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["src", ".env.example", "notes.txt"]);
        let src = files(root, "src", &deny).unwrap();
        assert_eq!(src["entries"].as_array().unwrap().len(), 1);
        for path in [".ssh", ".git", "src/.aws", "src/.AWS"] {
            assert_eq!(
                files(root, path, &deny).unwrap_err(),
                Code::PathDenied.failure(),
                "{path}"
            );
        }
    }

    #[test]
    fn search_drops_sensitive_results() {
        let dir = sensitive_repo("deny-search");
        let root = &dir.0;
        let deny = DenyList::default();
        let paths = |query: &str| -> Vec<String> {
            search(root, query, &deny).unwrap()["results"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["path"].as_str().unwrap().to_string())
                .collect()
        };
        assert!(paths("env").iter().all(|p| p == ".env.example"));
        assert!(paths("key").is_empty());
        assert!(paths("config").iter().all(|p| !p.starts_with(".git")));
        assert_eq!(paths("app"), ["src/app.rs"]);
        // The unfiltered index does list them.
        let index = files::list_project_files(&root.to_string_lossy()).unwrap();
        assert!(index.iter().any(|f| f.relative == ".env"));
    }

    #[test]
    fn changes_hide_the_content_of_sensitive_files() {
        let dir = sensitive_repo("deny-changes");
        let root = &dir.0;
        std::fs::write(root.join(".env"), "TOKEN=two\n").unwrap();
        std::fs::write(root.join("server.key"), "key-two\n").unwrap();
        std::fs::write(root.join("notes.txt"), "hello again\n").unwrap();
        let reply = changes(root, None, &DenyList::default()).unwrap();
        let entries = reply["files"].as_array().unwrap();
        let find = |name: &str| entries.iter().find(|e| e["relative"] == name).unwrap();
        for name in [".env", "server.key"] {
            let entry = find(name);
            assert_eq!(entry["status"], "modified");
            assert_eq!(entry["lines"], json!([]));
            assert_eq!(entry["hidden"], true);
            assert_eq!(entry["marker"], "hidden: sensitive file");
            assert!(entry.get("palette").is_none());
        }
        let shown = find("notes.txt");
        assert!(shown.get("hidden").is_none());
        assert!(!shown["lines"].as_array().unwrap().is_empty());
        let text = reply.to_string();
        assert!(!text.contains("TOKEN=") && !text.contains("key-two"));
    }

    #[test]
    fn a_sensitive_large_file_never_starts_a_highlight_job() {
        let dir = Temp::new("deny-job");
        let text = "fn main() { let s = \"x\"; }\n".repeat(8_000);
        std::fs::write(dir.0.join("secrets.rs"), &text).unwrap();
        std::fs::write(dir.0.join("big.rs"), &text).unwrap();
        let deny = DenyList::default();
        assert_eq!(
            file(&dir.0, "secrets.rs", &deny, &JobOwner::default()).unwrap_err(),
            Code::PathDenied.failure()
        );
        let allowed = file(&dir.0, "big.rs", &deny, &JobOwner::default()).unwrap();
        assert!(allowed.get("highlightJob").is_some() || allowed.get("highlighted").is_some());
    }
}
