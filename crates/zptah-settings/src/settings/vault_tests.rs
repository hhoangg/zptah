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
