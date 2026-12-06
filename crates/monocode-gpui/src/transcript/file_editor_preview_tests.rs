//! The file editor draws a markdown preview with the document view this layer installs.
use super::*;
use crate::{file_editor::FileEditor, git_status::ProjectGit, prefs::Preferences};
use gpui::{Focusable, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, point};

#[gpui::test]
fn a_markdown_file_previews_in_the_installed_document_view(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("monocode-md-preview-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("note.md");
    std::fs::write(&path, "# Preview\n").unwrap();
    let file = path.to_string_lossy().into_owned();
    let window = cx.update(|cx| {
        cx.set_global(Preferences {
            file_view_mode: "preview".into(),
            ..Default::default()
        });
        crate::input::bind(cx);
        crate::file_editor::bind(cx);
        install_markdown_preview(cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(600.), px(400.)),
                ))),
                ..Default::default()
            },
            |_, cx| {
                let git = cx.new(|cx| ProjectGit::new("/tmp".into(), cx));
                cx.new(|cx| FileEditor::new(file, git, cx))
            },
        )
        .unwrap()
    });
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    window
        .update(cx, |editor, _, cx| {
            let view = editor
                .markdown_preview()
                .expect("a markdown preview is built")
                .downcast::<TranscriptView>()
                .expect("the preview is a transcript document view");
            let view = view.read(cx);
            assert!(view.document);
            assert_eq!(
                view.file_link_base.as_deref(),
                Some(dir.to_string_lossy().as_ref())
            );
        })
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

fn open_preview_editor(cx: &mut TestAppContext, file: String) -> gpui::WindowHandle<FileEditor> {
    cx.update(|cx| {
        cx.set_global(Preferences {
            file_view_mode: "preview".into(),
            ..Default::default()
        });
        crate::input::bind(cx);
        crate::file_editor::bind(cx);
        install_markdown_preview(cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(600.), px(400.)),
                ))),
                ..Default::default()
            },
            |w, cx| {
                let git = cx.new(|cx| ProjectGit::new("/tmp".into(), cx));
                let view = cx.new(|cx| FileEditor::new(file, git, cx));
                w.focus(&view.focus_handle(cx), cx);
                view
            },
        )
        .unwrap()
    })
}

#[gpui::test]
fn a_remembered_markdown_preview_keeps_focus_and_find_switches_to_source(cx: &mut TestAppContext) {
    let path = std::env::temp_dir().join(format!("monocode-md-focus-{}.md", std::process::id()));
    std::fs::write(&path, "# Preview\n").unwrap();
    let window = open_preview_editor(cx, path.to_string_lossy().into_owned());
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    window
        .update(cx, |e, w, cx| {
            assert!(e.markdown_preview().is_some());
            assert!(e.is_previewing());
            assert!(e.focus().contains_focused(w, cx));
            assert!(!e.input.focus_handle(cx).is_focused(w));
        })
        .unwrap();
    cx.simulate_keystrokes("secondary-f");
    cx.run_until_parked();
    window
        .update(cx, |e, w, cx| {
            assert!(e.is_search_open());
            assert!(!e.is_previewing());
            assert!(e.search_input().focus_handle(cx).is_focused(w));
        })
        .unwrap();
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn review_focus_stays_in_a_markdown_preview_built_by_the_installed_view(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("monocode-md-review-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let preview = dir.join("preview.md");
    std::fs::write(&preview, "# Preview\n").unwrap();
    let cwd = dir.to_string_lossy().into_owned();
    let window = cx.update(|cx| {
        cx.set_global(Preferences {
            file_view_mode: "preview".into(),
            ..Default::default()
        });
        crate::input::bind(cx);
        crate::file_editor::bind(cx);
        install_markdown_preview(cx);
        cx.open_window(Default::default(), |_, cx| {
            let git = cx.new(|cx| ProjectGit::new(cwd.clone(), cx));
            cx.new(|cx| crate::review::ReviewPane::new(git, Default::default(), cx))
        })
        .unwrap()
    });
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |pane, w, cx| {
            pane.open(
                crate::review::ReviewTab::File {
                    cwd: cwd.clone(),
                    path: preview.to_string_lossy().into_owned(),
                },
                cx,
            );
            pane.focus_active(w, cx);
        })
        .unwrap();
    visual.run_until_parked();
    window
        .update(visual, |pane, w, cx| {
            let editor = pane.active_editor().unwrap();
            assert!(editor.read(cx).markdown_preview().is_some());
            assert!(editor.focus_handle(cx).contains_focused(w, cx));
            assert!(editor.focus_handle(cx).is_focused(w));
            assert!(!editor.read(cx).input.focus_handle(cx).is_focused(w));
        })
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
