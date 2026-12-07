//! A Mono's browser settings changed from a web device, applied to the roster.
use super::browser_tests::Fake;
use super::*;
use crate::monos::tests::setup;
use gpui::TestAppContext;
use monocode_core::mono::browser::web_setup::{Grant, Refusal};
use monocode_core::mono::browser::{BrowserLevel, MonoBrowser, MonoBrowserStore};
use serde_json::json;
use std::sync::Arc;

const NONE: Grant = Grant {
    setup_allowed: false,
    ticket: false,
};
const BOTH: Grant = Grant {
    setup_allowed: true,
    ticket: true,
};

#[gpui::test]
fn a_remote_browser_change_is_checked_saved_and_logged(cx: &mut TestAppContext) {
    let s = setup(cx);
    let id = s.id.clone();
    let ops = Arc::new(Fake::default());
    let o = ops.clone();
    s.manager.update(cx, |m, _| m.browser_ui.use_fakes(o));
    // The profiles Ardia lists for the web device become known.
    let profiles = super::browser_ui::BrowserOps::ardia_profiles(&*ops).unwrap();
    s.manager
        .update(cx, |m, _| m.remember_browser_profiles(profiles));
    let settings = s
        .manager
        .read_with(cx, |m, _| m.mobile_browser_settings(&id))
        .unwrap();
    let text = settings.to_string();
    assert!(
        text.contains("\"default\"") && text.contains("p-work-1"),
        "{text}"
    );
    assert_eq!(settings["fullAutoWarning"], BrowserLevel::FULL_AUTO_WARNING);
    // The web shows the desktop's own copy, so it follows every change of the Full auto rules:
    // a form sent again on an order or payment page, replacing a saved flow and blind pointer
    // clicks still ask at that level, saving a new flow and an ordinary form sent again do not.
    for phrase in [
        "sending a form again on an order, checkout, payment, booking, purchase, banking or account-security page",
        "replacing a saved flow",
        "blind pointer",
    ] {
        assert!(
            BrowserLevel::FULL_AUTO_WARNING.contains(phrase),
            "{phrase} is missing from the Full auto warning"
        );
        assert!(
            BrowserLevel::FullAuto.explanation().contains(phrase),
            "{phrase} is missing from the Full auto explanation"
        );
    }
    assert!(BrowserLevel::FULL_AUTO_WARNING.contains("saving a flow"));
    assert!(
        BrowserLevel::FullAuto
            .explanation()
            .contains("saving a new flow run without asking you")
    );
    let levels = settings["levels"].as_array().unwrap();
    assert_eq!(levels.len(), BrowserLevel::ALL.len());
    for (sent, level) in levels.iter().zip(BrowserLevel::ALL) {
        assert_eq!(sent["id"], level.id());
        assert_eq!(sent["label"], level.label());
        assert_eq!(sent["explanation"], level.explanation());
    }
    assert_eq!(settings["setting"]["enabled"], false);

    let update = |params: serde_json::Value, grant: Grant, cx: &mut TestAppContext| {
        let id = id.clone();
        s.manager.update(cx, move |m, cx| {
            m.mobile_browser_update(&id, &params, grant, "iPhone", cx)
        })
    };
    // Raising without the toggle and ticket is refused and nothing changes.
    assert_eq!(
        update(
            json!({"monoId": id, "enabled": true, "profileId": "default"}),
            NONE,
            cx
        ),
        Err(Refusal::SetupOff)
    );
    // An unknown profile is refused even with both.
    assert_eq!(
        update(
            json!({"monoId": id, "enabled": true, "profileId": "nope"}),
            BOTH,
            cx
        ),
        Err(Refusal::UnknownProfile)
    );
    let setting = |cx: &mut TestAppContext| {
        s.manager.read_with(cx, |m, _| {
            m.roster
                .get(&id)
                .and_then(|m| m.browser.clone())
                .unwrap_or_default()
        })
    };
    assert_eq!(setting(cx), MonoBrowser::default());
    // With both it is applied, named by the desktop's own profile name.
    let changed = update(
        json!({"monoId": id, "enabled": true, "profileId": "default"}),
        BOTH,
        cx,
    )
    .unwrap();
    assert!(changed.raised);
    assert_eq!(setting(cx).ardia_profile_name, "Personal");
    assert!(setting(cx).enabled);
    // Lowering needs nothing more than the call.
    let changed = update(json!({"monoId": id, "enabled": false}), NONE, cx).unwrap();
    assert!(!changed.raised);
    assert!(!setting(cx).enabled);
    // Both changes are in the Mono's browser activity log, with the device's name.
    let store = MonoBrowserStore::for_store(&locked(&s.store).unwrap()).unwrap();
    let log = store.recent(&id, 10);
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(
        log.iter()
            .all(|e| e.summary.starts_with("Changed from iPhone"))
    );
}
