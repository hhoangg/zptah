//! The pieces of the phone and web session catalog that read no live view: the session card
//! types, model ids, branch lookup and the project id on the wire.
use monocode_core::{provider::Kind, store::MobileSessionMetadata};
use std::collections::HashMap;

/// Read each checkout once per publication. Mobile republishes every few
/// seconds for every session's checkout, so this reads HEAD from disk rather
/// than starting Git; the last cached snapshot covers anything it can't read.
/// This runs after releasing the database lock, never on the UI thread.
pub fn checkout_branch(cwd: &str, branches: &mut HashMap<String, String>) -> String {
    let key = monocode_core::files::path_key(cwd);
    if let Some(branch) = branches.get(&key) {
        return branch.clone();
    }
    let branch = head_branch(std::path::Path::new(cwd))
        .or_else(|| crate::git_cache::get(cwd).and_then(|state| state.current))
        .unwrap_or_default();
    branches.insert(key, branch.clone());
    branch
}

/// The branch HEAD names, or a detached HEAD's short hash, found from any
/// folder inside the checkout. A linked worktree's `.git` file points at its
/// own Git directory.
fn head_branch(cwd: &std::path::Path) -> Option<String> {
    let (checkout, dot_git) = cwd
        .ancestors()
        .map(|dir| (dir, dir.join(".git")))
        .find(|(_, dot_git)| dot_git.exists())?;
    let git_dir = if dot_git.is_file() {
        let text = std::fs::read_to_string(&dot_git).ok()?;
        checkout.join(text.strip_prefix("gitdir:")?.trim())
    } else {
        dot_git
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: ") {
        Some(reference) => reference
            .strip_prefix("refs/heads/")
            .unwrap_or(reference)
            .to_owned(),
        None => head.chars().take(7).collect(),
    })
}

#[derive(Clone)]
pub struct LiveSession {
    pub loaded: bool,
    pub metadata: MobileSessionMetadata,
    pub busy: bool,
    pub waiting: Option<&'static str>,
}

/// The phone keeps model choices across desktop versions. Keep Tauri's
/// provider-qualified keys on the wire and native CLI IDs inside the desktop.
pub fn model_id(kind: Kind, model: Option<&str>) -> String {
    let native = model.and_then(|id| monocode_core::store::native_model(id, kind.id()));
    let id = match (kind, native.as_deref()) {
        (Kind::Claude, Some("claude-opus-4-6")) => "opus-4.6",
        (Kind::Claude, Some("claude-sonnet-4-6")) => "sonnet-4.6",
        (Kind::Claude, Some("claude-opus-4-5")) => "opus-4.5",
        (Kind::Claude, Some("claude-haiku-4-5")) => "haiku-4.5",
        (Kind::Claude, Some(id)) => id.strip_prefix("claude-").unwrap_or(id),
        (_, Some(id)) => id,
        (_, None) => "default",
    };
    format!("{}:{id}", kind.id())
}

pub fn metadata(
    saved: &MobileSessionMetadata,
    live: Option<&LiveSession>,
) -> MobileSessionMetadata {
    let mut value = live
        .filter(|live| live.loaded)
        .map_or_else(|| saved.clone(), |live| live.metadata.clone());
    if let Some(branch) = live
        .and_then(|live| live.metadata.branch.as_ref())
        .filter(|branch| !branch.is_empty())
    {
        value.branch = Some(branch.clone());
    }
    if value.worktree_removed {
        value.branch = None;
        value.worktree_cwd = None;
    }
    value
}

pub fn project_id(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
