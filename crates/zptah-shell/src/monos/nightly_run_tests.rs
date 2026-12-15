//! The nightly check's habit view is launched with what `start_run` gives it: no browser, Observe
//! autonomy and the MCP isolation, whatever the Mono's own settings.
use super::chief_tests::world_with;
use super::*;
use gpui::TestAppContext;
use monocode_core::mono::{autonomy::Level, browser::MonoBrowser, playbook};

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

#[gpui::test]
fn the_nightly_run_starts_without_browser_autonomy_or_user_mcp(cx: &mut TestAppContext) {
    let _clis = monocode_core::test_support::NoClis::new();
    // The run ends at once without a provider: keep every chat view made, to read its settings.
    let made = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let keep = made.clone();
    cx.update(|cx| {
        cx.observe_new::<crate::conversation::Conversation>(move |_, _, cx| {
            keep.borrow_mut().push(cx.entity());
        })
        .detach()
    });
    let w = world_with(cx, "claude", |roster, _| {
        let mono = &mut roster.monos[0];
        mono.browser = Some(MonoBrowser {
            enabled: true,
            ardia_profile: "default".into(),
            ..Default::default()
        });
        mono.autonomy.level = Level::Act;
    });
    let root = cx.update(|cx| w.manager.read(cx).root.clone());
    playbook::set_nightly(&root, &w.mono, true, now()).unwrap();
    mono::habits::update(&root, &w.mono, |all| {
        let habit = all
            .iter_mut()
            .find(|h| h.id == playbook::NIGHTLY_ID)
            .unwrap();
        habit.request_run()
    })
    .unwrap();
    w.manager.update(cx, |m, cx| m.tick_at(now(), cx));
    cx.run_until_parked();
    cx.update(|cx| {
        let run = made
            .borrow()
            .iter()
            .find(|v| v.read(cx).summary.title.contains(playbook::NIGHTLY_NAME))
            .cloned()
            .expect("the nightly check started");
        let settings = &run.read(cx).settings;
        let context = settings.mono.as_ref().expect("the run is the Mono's");
        assert!(context.mono.browser.is_none());
        assert_eq!(context.mono.autonomy.level, Level::Observe);
        assert!(settings.isolate_mcp);
        assert_eq!(settings.access, monocode_core::agent::AccessMode::ReadOnly);
    });
}
