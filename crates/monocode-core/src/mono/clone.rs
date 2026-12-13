//! Clone Mono (spec section 11): a new Mono that starts from a copy of another one's soul,
//! memory, habits (paused), heartbeat setting and browser setup, with an empty chat.
//!
//! The work splits in three so a caller on the UI thread never blocks on the update queue:
//! [`prepare`] builds the new Mono from the roster, [`copy_files`] does the blocking file work
//! (run it off the main thread), and [`Roster::add_clone`] appends the result.

use super::browser::MonoBrowserStore;
use super::{chief, files, habits, update_queue, ChatDefaults, ChatType, Mono, Roster};
use std::path::Path;
use std::sync::mpsc::Receiver;

/// The Mono a clone of `source_id` starts as. Nothing is written and nothing is added to the
/// roster. `chat_defaults` are the source's current chat settings (the UI knows them); `None`
/// keeps the ones the source itself was given. `chat_type` is the current "Chat type for new Monos".
pub fn prepare(
    roster: &Roster,
    source_id: &str,
    name: &str,
    chat_defaults: Option<ChatDefaults>,
    chat_type: ChatType,
) -> Result<Mono, String> {
    if source_id == chief::FILES_ID {
        return Err("The Chief cannot be cloned".into());
    }
    let source = roster.get(source_id).ok_or("Unknown Mono")?;
    let (mascot, color) = roster.fresh_look();
    let mut clone = Mono {
        name: name.into(),
        mascot,
        color,
        chat_type,
        projects: source.projects.clone(),
        show_started_sessions_in_sidebar: source.show_started_sessions_in_sidebar,
        use_sidebar_folders: source.use_sidebar_folders,
        background: source.background.clone(),
        subsessions: source.subsessions.clone(),
        emoji: source.emoji.clone(),
        badge_emoji: source.badge_emoji.clone(),
        browser: source.browser.clone(),
        accept_peer_messages: source.accept_peer_messages,
        hidden: source.hidden,
        heartbeat_minutes: source.heartbeat_minutes,
        heartbeat_paused: source.heartbeat_minutes > 0,
        chat_defaults: chat_defaults.or_else(|| source.chat_defaults.clone()),
        ..Default::default()
    };
    clone.normalize();
    if clone.name.is_empty() {
        return Err("Give the clone a name".into());
    }
    Ok(clone)
}

/// The source's files, read on its update queue and not yet waited for. Created by
/// [`start_read`], which does not block, so the position in the queue is fixed at that call.
pub struct PendingRead {
    receiver: Receiver<Result<Result<files::CopiedFiles, String>, String>>,
}

/// Queues the read of the source's files (soul, memory, habits) behind the writes queued so far
/// and returns at once. Finish with [`finish_copy`] (blocks) on a worker thread.
pub fn start_read(root: &Path, source_id: &str) -> Result<PendingRead, String> {
    if source_id == chief::FILES_ID {
        return Err("The Chief cannot be cloned".into());
    }
    let (root, id) = (root.to_path_buf(), source_id.to_string());
    let receiver = update_queue::submit(source_id, move || files::read_for_clone(&root, &id));
    Ok(PendingRead { receiver })
}

/// Waits for the read, then writes the new Mono's folder under the files lock (not held while
/// waiting for the queue) and copies its browser rules row. On failure the folder this call
/// created is removed and the reason is returned.
pub fn finish_copy(
    root: &Path,
    browser: Option<&MonoBrowserStore>,
    source_id: &str,
    clone: &Mono,
    read: PendingRead,
) -> Result<(), String> {
    let mut copied = read
        .receiver
        .recv()
        .map_err(|_| "Mono update queue stopped".to_string())???;
    copied.habits = habits::paused_copy(copied.habits.as_deref())?;
    files::write_new_mono(root, &clone.id, &copied)?;
    if let Some(browser) = browser {
        if let Err(error) = browser.copy_rules(source_id, &clone.id) {
            discard(root, Some(browser), &clone.id);
            return Err(error);
        }
    }
    Ok(())
}

/// Removes what a finished [`finish_copy`] left for a clone that will not be added to the roster:
/// its folder and its browser rules row.
pub fn discard(root: &Path, browser: Option<&MonoBrowserStore>, clone_id: &str) {
    if let Some(browser) = browser {
        let _ = browser.delete_mono(clone_id);
    }
    if files::valid_id(clone_id) {
        let _ = std::fs::remove_dir_all(root.join(clone_id));
    }
}

/// [`start_read`] and [`finish_copy`] in one call: blocks on the source's update queue, so call
/// it from a worker thread.
pub fn copy_files(
    root: &Path,
    browser: Option<&MonoBrowserStore>,
    source_id: &str,
    clone: &Mono,
) -> Result<(), String> {
    let read = start_read(root, source_id)?;
    finish_copy(root, browser, source_id, clone, read)
}

/// The chat settings a Mono's saved session runs with, read from the store: for a source whose
/// chat is not loaded in the UI.
pub fn stored_defaults(store: &crate::store::Store, session: i64) -> Option<ChatDefaults> {
    let summary = store.mono_session(session).ok()??;
    let settings = store.agent_settings(session).ok()?.unwrap_or_default();
    Some(ChatDefaults {
        harness: Some(summary.provider),
        model: settings.model,
        effort: settings.effort,
        account: Some(settings.account.id).filter(|id| id != crate::accounts::DEFAULT),
        access: None,
    })
}

impl Roster {
    /// Appends a prepared clone at the end of the roster, after its files were copied.
    pub fn add_clone(&mut self, mut clone: Mono) -> &Mono {
        // Another Mono may have been added while the files were copied: pick the look now.
        let (mascot, color) = self.fresh_look();
        clone.mascot = mascot;
        clone.color = color;
        self.monos.push(clone);
        self.monos.last().unwrap()
    }

    /// The whole clone in one call (prepare, copy, append). Blocks on the source's update
    /// queue, so call it from a worker thread. On failure the roster is unchanged.
    #[cfg(test)]
    pub(crate) fn clone_mono(
        &mut self,
        root: &Path,
        browser: Option<&MonoBrowserStore>,
        source_id: &str,
        name: &str,
        chat_defaults: Option<ChatDefaults>,
    ) -> Result<&Mono, String> {
        let clone = prepare(self, source_id, name, chat_defaults, ChatType::Single)?;
        copy_files(root, browser, source_id, &clone)?;
        Ok(self.add_clone(clone))
    }
}

#[cfg(test)]
#[path = "clone_tests.rs"]
mod tests;
