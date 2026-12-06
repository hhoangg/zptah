//! The file editor draws a markdown preview with the document view this layer installs.
use super::*;
use crate::{file_editor::FileEditor, git_status::ProjectGit, prefs::Preferences};
use gpui::{TestAppContext, VisualTestContext, WindowBounds, WindowOptions, point};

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
