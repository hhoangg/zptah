//! Settings > Vault: add, list without values, edit, reveal behind the confirm modal, delete.
//! The store lives in a temporary folder; values are obviously fake.
use super::*;
use crate::settings::cloud_env::StoreHandle;
use gpui::{
    Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowHandle, WindowOptions, point,
    size,
};
use monocode_core::store::Store;
use std::sync::{Arc, Mutex};

const FAKE: &str = "fake-vault-value-123";
const NEW_FAKE: &str = "fake-vault-value-456";

struct TempDir(std::path::PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(cx: &mut TestAppContext) -> (TempDir, WindowHandle<SettingsView>) {
    let dir = std::env::temp_dir().join(format!(
        "zptah-vault-settings-{}-{}",
        std::process::id(),
        monocode_core::time::now_ms()
    ));
    let store = Store::open(&dir.join("monocode.db")).unwrap();
    let store = StoreHandle(Arc::new(Mutex::new(store)));
    let window = cx.update(|cx| {
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1200.), px(1400.)),
                ))),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| {
                    let mut view = SettingsView::new(
                        Section::General,
                        Preferences::default(),
                        SettingsContext {
                            store: Some(store),
                            ..Default::default()
                        },
                        cx,
                    );
                    view.discovery_task = None;
                    view.discovery_loading = false;
                    view
                })
            },
        )
        .unwrap()
    });
    window
        .update(cx, |view, _, cx| view.select_section(Section::Vault, cx))
        .unwrap();
    cx.run_until_parked();
    cx.refresh().unwrap();
    cx.run_until_parked();
    (TempDir(dir), window)
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    visual.refresh().unwrap();
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"));
    visual.simulate_click(bounds.center(), Default::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    visual.run_until_parked();
}

fn has(visual: &mut VisualTestContext, selector: &'static str) -> bool {
    visual.refresh().unwrap();
    visual.debug_bounds(selector).is_some()
}

/// Fills the open form: name, site, username, value, note (`None` leaves a field as it is).
fn fill(
    window: &WindowHandle<SettingsView>,
    visual: &mut VisualTestContext,
    fields: [Option<&str>; 5],
) {
    window
        .update(visual, |view, _, cx| {
            let inputs = view.vault.inputs.as_ref().expect("the form is open");
            let all = [
                &inputs.name,
                &inputs.origin,
                &inputs.username,
                &inputs.value,
                &inputs.note,
            ];
            for (input, text) in all.into_iter().zip(fields) {
                if let Some(text) = text {
                    input.update(cx, |input, cx| input.set_text(text.into(), cx));
                }
            }
        })
        .unwrap();
    visual.run_until_parked();
}

fn names(window: &WindowHandle<SettingsView>, visual: &mut VisualTestContext) -> Vec<String> {
    window
        .update(visual, |view, _, _| match &view.vault.list {
            pages::vault::VaultList::Ready(entries) => {
                entries.iter().map(|entry| entry.name.clone()).collect()
            }
            _ => Vec::new(),
        })
        .unwrap()
}

fn value_text(
    window: &WindowHandle<SettingsView>,
    visual: &mut VisualTestContext,
) -> Option<String> {
    window
        .update(visual, |view, _, _| {
            view.vault
                .revealed
                .as_ref()
                .map(|(_, value)| value.as_str().to_owned())
        })
        .unwrap()
}

#[gpui::test]
fn the_vault_page_adds_edits_reveals_after_confirming_and_deletes(cx: &mut TestAppContext) {
    let (_dir, window) = open(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    // Add.
    click(visual, "settings-vault-add");
    assert!(has(visual, "settings-vault-form"));
    window
        .update(visual, |view, _, cx| {
            let inputs = view.vault.inputs.as_ref().unwrap();
            assert!(
                inputs.value.read(cx).is_secret(),
                "the value field is masked"
            );
        })
        .unwrap();
    fill(
        &window,
        visual,
        [
            Some("Shop"),
            Some("https://shop.example"),
            Some("me@example.test"),
            Some(FAKE),
            Some("test entry"),
        ],
    );
    click(visual, "settings-vault-form-save");
    assert!(
        !has(visual, "settings-vault-form"),
        "a save closes the form"
    );
    // The list shows the name, never the value.
    assert_eq!(names(&window, visual), ["Shop"]);
    assert!(has(visual, "settings-vault-row-0"));
    assert_eq!(value_text(&window, visual), None);
    let debug = window
        .update(visual, |view, _, _| match &view.vault.list {
            pages::vault::VaultList::Ready(entries) => format!("{entries:?}"),
            _ => String::new(),
        })
        .unwrap();
    assert!(!debug.contains(FAKE), "{debug}");
    // Edit: rename and leave the value empty, which keeps it.
    click(visual, "settings-vault-edit-0");
    fill(&window, visual, [Some("Store"), None, None, None, None]);
    window
        .update(visual, |view, _, cx| {
            let inputs = view.vault.inputs.as_ref().unwrap();
            assert_eq!(
                inputs.value.read(cx).content.as_ref(),
                "",
                "never prefilled"
            );
        })
        .unwrap();
    click(visual, "settings-vault-form-save");
    assert_eq!(names(&window, visual), ["Store"]);
    // Reveal needs the confirmation: Cancel shows nothing.
    click(visual, "settings-vault-reveal-0");
    assert!(has(visual, "settings-vault-confirm"));
    assert_eq!(value_text(&window, visual), None);
    click(visual, "settings-vault-confirm-cancel");
    assert!(!has(visual, "settings-vault-confirm"));
    assert_eq!(value_text(&window, visual), None);
    // Confirmed: the kept value shows.
    click(visual, "settings-vault-reveal-0");
    click(visual, "settings-vault-confirm-ok");
    assert_eq!(value_text(&window, visual).as_deref(), Some(FAKE));
    // A new value through Edit hides the old revealed copy.
    click(visual, "settings-vault-edit-0");
    fill(&window, visual, [None, None, None, Some(NEW_FAKE), None]);
    click(visual, "settings-vault-form-save");
    assert_eq!(value_text(&window, visual), None);
    click(visual, "settings-vault-reveal-0");
    click(visual, "settings-vault-confirm-ok");
    assert_eq!(value_text(&window, visual).as_deref(), Some(NEW_FAKE));
    // Leaving the page hides it.
    window
        .update(visual, |view, _, cx| {
            view.select_section(Section::General, cx)
        })
        .unwrap();
    visual.run_until_parked();
    assert_eq!(value_text(&window, visual), None);
    window
        .update(visual, |view, _, cx| {
            view.select_section(Section::Vault, cx)
        })
        .unwrap();
    visual.run_until_parked();
    // Delete asks first, then removes the entry.
    click(visual, "settings-vault-delete-0");
    assert!(has(visual, "settings-vault-confirm"));
    assert_eq!(names(&window, visual), ["Store"]);
    click(visual, "settings-vault-confirm-ok");
    assert!(names(&window, visual).is_empty());
    assert!(!has(visual, "settings-vault-row-0"));
}

fn clipboard_text(cx: &mut TestAppContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

#[test]
fn the_clipboard_is_cleared_only_while_it_still_holds_the_copied_value() {
    use pages::vault::transfer_ui::should_clear;
    assert!(should_clear(Some(FAKE), FAKE));
    assert!(
        !should_clear(Some(NEW_FAKE), FAKE),
        "the user copied something else"
    );
    assert!(!should_clear(None, FAKE));
}

#[gpui::test]
fn copy_puts_the_value_on_the_clipboard_and_clears_it_after_30_seconds(cx: &mut TestAppContext) {
    use pages::vault::transfer_ui::CLIPBOARD_CLEAR_AFTER;
    let (_dir, window) = open(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    click(visual, "settings-vault-add");
    fill(
        &window,
        visual,
        [Some("Shop"), None, None, Some(FAKE), None],
    );
    click(visual, "settings-vault-form-save");
    // Copy asks first, like Reveal, and needs no value on screen.
    click(visual, "settings-vault-copy-0");
    assert!(
        !matches!(clipboard_text(cx).as_deref(), Some(FAKE)),
        "nothing is copied before the user confirms"
    );
    click(visual, "settings-vault-confirm-ok");
    assert_eq!(value_text(&window, visual), None);
    assert_eq!(clipboard_text(cx).as_deref(), Some(FAKE));
    cx.executor()
        .advance_clock(CLIPBOARD_CLEAR_AFTER + std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(
        matches!(clipboard_text(cx).as_deref(), None | Some("")),
        "cleared (an empty clipboard reads back as None on some platforms)"
    );
    // Something copied since is left alone.
    click(visual, "settings-vault-copy-0");
    click(visual, "settings-vault-confirm-ok");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("fake-other-text".into()));
    cx.executor()
        .advance_clock(CLIPBOARD_CLEAR_AFTER + std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(clipboard_text(cx).as_deref(), Some("fake-other-text"));
}

#[gpui::test]
fn a_clear_the_system_drops_is_retried_until_it_lands(cx: &mut TestAppContext) {
    use pages::vault::transfer_ui::{CLIPBOARD_CLEAR_AFTER, DROP_CLEAR_WRITES};
    let (_dir, window) = open(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    click(visual, "settings-vault-add");
    fill(
        &window,
        visual,
        [Some("Shop"), None, None, Some(FAKE), None],
    );
    click(visual, "settings-vault-form-save");
    DROP_CLEAR_WRITES.with(|drop| drop.set(true));
    click(visual, "settings-vault-copy-0");
    click(visual, "settings-vault-confirm-ok");
    cx.executor()
        .advance_clock(CLIPBOARD_CLEAR_AFTER + std::time::Duration::from_secs(10));
    cx.run_until_parked();
    assert_eq!(
        clipboard_text(cx).as_deref(),
        Some(FAKE),
        "the dropped write left the value in place"
    );
    // A window has focus again: the write now goes through on the next retry.
    DROP_CLEAR_WRITES.with(|drop| drop.set(false));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    assert!(matches!(clipboard_text(cx).as_deref(), None | Some("")));
}

#[gpui::test]
fn reveal_shows_the_whole_value_and_hide_empties_it(cx: &mut TestAppContext) {
    let (_dir, window) = open(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    let long = format!("fake-{}", "long-value-".repeat(30));
    click(visual, "settings-vault-add");
    fill(
        &window,
        visual,
        [Some("Token"), None, None, Some(&long), None],
    );
    click(visual, "settings-vault-form-save");
    click(visual, "settings-vault-reveal-0");
    click(visual, "settings-vault-confirm-ok");
    let shown = |window: &WindowHandle<SettingsView>, visual: &mut VisualTestContext| {
        window
            .update(visual, |view, _, cx| {
                view.vault
                    .revealed_view
                    .as_ref()
                    .map(|input| input.read(cx).content.to_string())
            })
            .unwrap()
    };
    assert_eq!(shown(&window, visual).as_deref(), Some(long.as_str()));
    click(visual, "settings-vault-reveal-0");
    assert_eq!(
        shown(&window, visual),
        None,
        "the input and its undo history are dropped"
    );
}

#[gpui::test]
fn export_and_import_move_entries_through_an_encrypted_file(cx: &mut TestAppContext) {
    let (dir, window) = open(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    click(visual, "settings-vault-add");
    fill(
        &window,
        visual,
        [Some("Shop"), None, None, Some(FAKE), None],
    );
    click(visual, "settings-vault-form-save");
    let file = dir.0.join("export.json");
    let set =
        |window: &WindowHandle<SettingsView>, visual: &mut VisualTestContext, texts: [&str; 3]| {
            window
                .update(visual, |view, _, cx| {
                    let inputs = view.vault.transfer.inputs.as_ref().unwrap();
                    for (input, text) in [&inputs.path, &inputs.passphrase, &inputs.repeat]
                        .into_iter()
                        .zip(texts)
                    {
                        input.update(cx, |input, cx| input.set_text(text.into(), cx));
                    }
                })
                .unwrap();
            visual.run_until_parked();
        };
    // Export asks first, then writes a file with no plain value in it.
    click(visual, "settings-vault-export");
    assert!(has(visual, "settings-vault-confirm"));
    click(visual, "settings-vault-confirm-ok");
    assert!(has(visual, "settings-vault-transfer"));
    let path = file.to_string_lossy().to_string();
    set(&window, visual, [&path, "fake passphrase 1", "different"]);
    click(visual, "settings-vault-transfer-run");
    assert!(!file.exists(), "mismatched passphrases write nothing");
    set(
        &window,
        visual,
        [&path, "fake passphrase 1", "fake passphrase 1"],
    );
    click(visual, "settings-vault-transfer-run");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains(FAKE) && !text.contains("Shop"));
    // Delete the entry, then import it back.
    click(visual, "settings-vault-delete-0");
    click(visual, "settings-vault-confirm-ok");
    assert!(names(&window, visual).is_empty());
    click(visual, "settings-vault-import");
    set(&window, visual, [&path, "wrong passphrase", ""]);
    click(visual, "settings-vault-transfer-run");
    assert!(
        names(&window, visual).is_empty(),
        "a wrong passphrase adds nothing"
    );
    set(&window, visual, [&path, "fake passphrase 1", ""]);
    click(visual, "settings-vault-transfer-run");
    assert_eq!(names(&window, visual), ["Shop"]);
    click(visual, "settings-vault-reveal-0");
    click(visual, "settings-vault-confirm-ok");
    assert_eq!(value_text(&window, visual).as_deref(), Some(FAKE));
}
