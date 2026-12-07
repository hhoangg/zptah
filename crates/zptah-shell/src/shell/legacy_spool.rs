//! Cleanup of what the removed terminal mode left on disk.
use super::*;

/// The folder older builds spooled Claude hook events in, under the app's data folder.
const LEGACY_SPOOL: &str = "tui-hooks-native";

impl Shell {
    /// Removes the app's own leftover hook spool. Only that exact folder, errors ignored, off
    /// the UI thread. Nothing was ever written to the user's Claude settings, so there is
    /// nothing to undo there.
    pub(super) fn remove_legacy_tui_spool(&self, cx: &mut Context<Self>) {
        let dir = locked(&self.store)
            .ok()
            .and_then(|store| store.data_dir().map(|dir| dir.join(LEGACY_SPOOL)));
        if let Some(dir) = dir {
            cx.background_executor()
                .spawn(async move {
                    let _ = std::fs::remove_dir_all(dir);
                })
                .detach();
        }
    }
}
