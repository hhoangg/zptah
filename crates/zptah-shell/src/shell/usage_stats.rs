//! Usage statistics in the window: the one question, and what is counted from here.
//! The rules live in `monocode_core::usage_stats`.
use super::*;
use crate::settings::Section;
use monocode_core::usage_stats::{self, Actor, Event, Feature};

pub(super) fn count_terminal(actor: Actor) {
    usage_stats::record(actor, Event::TerminalOpened);
}

impl Shell {
    /// At launch and when the window comes to the front: the app was used today, and what is set
    /// up. Each is sent as a yes for the day, however often this runs.
    pub(super) fn count_daily_use(&mut self, cx: &mut Context<Self>) {
        if !usage_stats::status().on() {
            return;
        }
        usage_stats::record(Actor::Person, Event::AppOpened);
        if self.web_status().is_some_and(|web| web.paired) {
            usage_stats::record(
                Actor::Person,
                Event::FeatureOn {
                    feature: Feature::Phone,
                },
            );
        }
        let store = self.store.clone();
        cx.background_executor()
            .spawn(async move {
                let Some(slack) = locked(&store)
                    .ok()
                    .and_then(|store| monocode_core::slack::watch::Shared::for_store(&store).ok())
                    .map(|shared| shared.snapshot())
                    .filter(|slack| slack.enabled)
                else {
                    return;
                };
                for (on, feature) in [
                    (slack.identity.is_some(), Feature::Slack),
                    (!slack.dot.user_id.is_empty(), Feature::Dot),
                ] {
                    if on {
                        usage_stats::record(Actor::Person, Event::FeatureOn { feature });
                    }
                }
            })
            .detach();
    }

    fn answer_usage_question(&mut self, share: bool, cx: &mut Context<Self>) {
        if !usage_stats::set_agreed(share) {
            self.error = Some("Your usage statistics choice could not be saved.".into());
        }
        if share {
            self.count_daily_use(cx);
        }
        self.sync_settings(cx);
        cx.notify();
    }

    /// Asked until it is answered, and never again after. It sits with the notices and blocks
    /// nothing; a build that cannot send never shows it. Settings > Privacy hides it: the card
    /// would cover the switch there, and that switch answers it.
    pub(super) fn usage_question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let on_privacy = self
            .settings
            .as_ref()
            .is_some_and(|settings| settings.read(cx).section == Section::Privacy);
        if on_privacy || !usage_stats::status().should_ask() {
            return None;
        }
        Some(
            crate::modal::card()
                .id("usage-question")
                .debug_selector(|| "usage-question".into())
                .w_full()
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .occlude()
                .child(crate::modal::title("Share anonymous usage?"))
                .child(crate::modal::body(
                    "Once a day, counts of which features you and your Monos use go to PostHog under a random id made only for this. No messages, names, files or paths. Settings > Privacy changes it and shows what is sent.",
                ))
                .child(
                    crate::modal::actions()
                        .child(
                            crate::modal::ghost_button("usage-not-now", "Not now")
                                .debug_selector(|| "usage-not-now".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.answer_usage_question(false, cx)
                                })),
                        )
                        .child(
                            crate::modal::primary_button("usage-share", "Share anonymous usage")
                                .debug_selector(|| "usage-share".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.answer_usage_question(true, cx)
                                })),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::{settings::Section, shell::tests::window};
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use monocode_core::usage_stats::{self, Config, Recorder};

    fn click(visual: &mut VisualTestContext, selector: &'static str) {
        let at = visual.debug_bounds(selector).expect(selector).center();
        visual.simulate_click(at, Modifiers::default());
        visual.run_until_parked();
    }

    // The recorder is per process; nextest runs each test in its own.
    #[gpui::test]
    fn the_question_is_answered_once_and_settings_shows_and_deletes_what_waits(
        cx: &mut TestAppContext,
    ) {
        let dir = std::env::temp_dir().join(format!("zptah-usage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(usage_stats::FILE);
        // Nothing listens there, and nothing is due before the test ends.
        usage_stats::install(Recorder::open(
            file.clone(),
            Ok(Config::for_test("http://127.0.0.1:9")),
        ));
        let (window, _, _) = window(cx);
        cx.refresh().unwrap();
        cx.run_until_parked();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        assert!(visual.debug_bounds("usage-question").is_some());
        assert!(!file.exists(), "nothing is written before the answer");

        // The card would cover the Privacy switch, so that page goes without it.
        window
            .update(visual, |shell, window, cx| {
                shell.open_settings(Section::Privacy, window, cx)
            })
            .unwrap();
        visual.run_until_parked();
        assert!(visual.debug_bounds("settings-toggle-usage-stats").is_some());
        assert!(visual.debug_bounds("usage-question").is_none());
        click(visual, "settings-nav-general");
        assert!(visual.debug_bounds("usage-question").is_some());

        click(visual, "usage-share");
        assert!(usage_stats::status().on());
        assert!(visual.debug_bounds("usage-question").is_none());
        assert!(usage_stats::preview().unwrap().contains("app_opened"));

        click(visual, "settings-nav-privacy");
        click(visual, "usage-preview");
        assert!(visual.debug_bounds("usage-payload").is_some());

        click(visual, "settings-toggle-usage-stats");
        assert!(!usage_stats::status().on() && !usage_stats::status().should_ask());
        assert!(visual.debug_bounds("usage-payload").is_none());
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(
            !saved.contains("app_opened") && !saved.contains("install_id"),
            "{saved}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
