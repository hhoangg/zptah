//! The dialog quitting asks when something would be lost.
use super::*;

/// What the one quit dialog says.
pub(super) struct QuitPrompt {
    pub message: String,
    pub detail: Option<String>,
    pub confirm: &'static str,
}

/// The dialog for what quitting would lose, or none when nothing would be.
pub(super) fn quit_prompt(unsaved_files: bool) -> Option<QuitPrompt> {
    unsaved_files.then(|| QuitPrompt {
        message: "Quit with unsaved file edits?".into(),
        detail: Some("Save your files before quitting to keep your changes.".into()),
        confirm: "Quit Without Saving",
    })
}

impl Shell {
    /// The dialog quitting needs, if anything would be lost.
    pub(super) fn quit_prompt(&self, cx: &App) -> Option<QuitPrompt> {
        quit_prompt(self.unsaved_files(cx))
    }
    /// Closing the window ends the app, so it asks what quitting asks.
    pub(super) fn close_needs_confirmation(&self, cx: &App) -> bool {
        self.quit_prompt(cx).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quit_prompt_asks_only_for_unsaved_file_edits() {
        assert!(quit_prompt(false).is_none());
        let unsaved = quit_prompt(true).unwrap();
        assert_eq!(unsaved.message, "Quit with unsaved file edits?");
        assert_eq!(
            unsaved.detail.as_deref(),
            Some("Save your files before quitting to keep your changes.")
        );
        assert_eq!(unsaved.confirm, "Quit Without Saving");
    }
}
