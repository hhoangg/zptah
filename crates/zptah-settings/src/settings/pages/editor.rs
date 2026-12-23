//! EditorPage: files, code review, the terminal and the panels.
use crate::settings::SettingsView;
use gpui::{AnyElement, Context};

impl SettingsView {
    pub(super) fn editor_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.prefs.clone();
        let files = vec![
            self.row(
                Some("file-tabs"),
                true,
                "File tabs",
                Some("Choose where files open.".into()),
                vec![self.segmented(
                    "file-tabs",
                    "File tabs",
                    &p.file_tabs,
                    &[("pane", "Beside chat"), ("workspace", "Top bar")],
                    cx,
                    |this, v, cx| this.update(cx, |p| p.file_tabs = v.into()),
                )],
            ),
            self.row(
                Some("file-word-wrap"),
                false,
                "Word wrap",
                Some("Wrap long lines to fit the editor.".into()),
                vec![self.toggle(
                    "file-word-wrap",
                    "Word wrap",
                    p.file_word_wrap,
                    false,
                    cx,
                    |this, on, cx| this.update(cx, |p| p.file_word_wrap = on),
                )],
            ),
            self.row(
                Some("format-on-save"),
                false,
                "Format on save",
                Some("Format supported files with Prettier before saving.".into()),
                vec![self.toggle(
                    "format-on-save",
                    "Format on save",
                    p.format_on_save,
                    false,
                    cx,
                    |this, on, cx| this.update(cx, |p| p.format_on_save = on),
                )],
            ),
            self.row(
                Some("show-excluded-files"),
                false,
                "Show excluded files",
                Some("Show files and folders Git excludes, such as build output and dependencies, in the explorer.".into()),
                vec![self.toggle(
                    "show-excluded-files",
                    "Show excluded files",
                    p.show_excluded_files,
                    false,
                    cx,
                    |this, on, cx| this.update(cx, |p| p.show_excluded_files = on),
                )],
            ),
        ];
        let review = vec![
            self.row(
                Some("diff-view"),
                true,
                "Diff view",
                Some("Review changes in the editor or in a combined diff.".into()),
                vec![self.segmented(
                    "diff-view",
                    "Diff view",
                    &p.diff_view,
                    &[("editor", "Editor"), ("unified", "Unified")],
                    cx,
                    |this, v, cx| this.update(cx, |p| p.diff_view = v.into()),
                )],
            ),
            self.row(
                Some("inline-blame"),
                false,
                "Inline blame",
                Some(
                    "Show who last changed the line under the cursor, and when, at the end of that line."
                        .into(),
                ),
                vec![self.toggle(
                    "inline-blame",
                    "Inline blame",
                    p.editor_inline_blame,
                    false,
                    cx,
                    |this, on, cx| this.update(cx, |p| p.editor_inline_blame = on),
                )],
            ),
        ];
        let terminal = vec![
            self.row(
                Some("terminal-placement"),
                true,
                "Terminal placement",
                Some("Where new terminals open: docked below the chat, as a tab in the right panel (Focused layout), or as their own tabs in the title bar.".into()),
                vec![self.segmented(
                    "terminal-placement",
                    "Terminal placement",
                    p.terminal_placement(),
                    &[("bottom", "Bottom"), ("panel", "Side panel"), ("title", "Title bar")],
                    cx,
                    |this, v, cx| this.update(cx, |p| p.set_terminal_placement(v)),
                )],
            ),
            self.row(
                Some("action-opens-terminal"),
                false,
                "Show terminal for actions",
                Some(
                    "Open the terminal when an action runs. Off, actions run in the background."
                        .into(),
                ),
                vec![self.toggle(
                    "action-opens-terminal",
                    "Show terminal for actions",
                    p.action_opens_terminal,
                    false,
                    cx,
                    |this, on, cx| this.update(cx, |p| p.action_opens_terminal = on),
                )],
            ),
        ];
        let panels = vec![
            self.row(
                Some("notes"),
                true,
                "Notes",
                Some("Show Notes in project navigation. Mention saved notes with @note.".into()),
                vec![
                    self.toggle("notes", "Notes", p.notes, false, cx, |this, on, cx| {
                        this.update(cx, |p| p.notes = on)
                    }),
                ],
            ),
            self.row(
                Some("working-agents"),
                false,
                "Working agents",
                Some("Show active chats across projects. Finished chats stay until opened.".into()),
                vec![self.toggle(
                    "working-agents",
                    "Working agents",
                    p.working_agents,
                    false,
                    cx,
                    |this, on, cx| this.update(cx, |p| p.working_agents = on),
                )],
            ),
        ];
        vec![
            self.group(None, true, "Files", None, None, files),
            self.group(None, false, "Code review", None, None, review),
            self.group(None, false, "Terminal", None, None, terminal),
            self.group(None, false, "Panels", None, None, panels),
        ]
    }
}
