//! PrivacyPage: the usage statistics switch and what is waiting to be sent.
use crate::settings::{SettingsView, widgets::secondary_button};
use crate::theme::*;
use gpui::{AnyElement, Context, div, prelude::*, px};
use monocode_core::usage_stats::{self, Inactive, Status};

/// Why the switch cannot be turned on, in the user's words.
fn inactive_reason(reason: Inactive) -> &'static str {
    match reason {
        Inactive::NoKey => {
            "This build has no analytics key, so nothing is counted and nothing is sent."
        }
        Inactive::Development => "Development builds and development data never send anything.",
        Inactive::DoNotTrack => "DO_NOT_TRACK is set, so nothing is counted and nothing is sent.",
    }
}

const ABOUT: &str = "Off unless you turn it on. Once a day, counts of which features you and your Monos use go to PostHog, with the app version, OS and processor type, under a random id made only for this. Never message text, prompts, file names or paths, project, repository, branch, Mono or account names, emails, URLs, hosts, error text or session ids. Turning it off deletes the counts and the id.";

impl SettingsView {
    pub(super) fn privacy_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let status: Status = usage_stats::status();
        if !status.on() {
            self.usage_preview = false;
        }
        let description = match status.inactive {
            Some(reason) => format!("{ABOUT} {}", inactive_reason(reason)),
            None => ABOUT.into(),
        };
        let shown = self.usage_preview;
        let label = if shown { "Hide" } else { "Show" };
        let mut rows = vec![
            self.row(
                Some("usage-stats"),
                true,
                "Share anonymous usage",
                Some(description.into()),
                vec![self.toggle(
                    "usage-stats",
                    "Share anonymous usage",
                    status.on(),
                    status.inactive.is_some(),
                    cx,
                    |this, on, cx| {
                        this.usage_unsaved = !usage_stats::set_agreed(on);
                        cx.notify();
                    },
                )],
            ),
            self.row(
                Some("usage-preview"),
                false,
                "See what is sent",
                Some(
                    "The exact request body waiting on this computer. A day is sent after it ends."
                        .into(),
                ),
                vec![
                    secondary_button("usage-preview", "See what is sent", false, !status.on())
                        .debug_selector(|| "usage-preview".into())
                        .child(label)
                        .when(status.on(), |button| {
                            button.on_click(cx.listener(|this, _, _, cx| {
                                this.usage_preview = !this.usage_preview;
                                cx.notify();
                            }))
                        })
                        .into_any_element(),
                ],
            ),
        ];
        if shown {
            let preview = usage_stats::preview().unwrap_or_else(|| "Nothing is waiting.".into());
            rows.push(
                div()
                    .id("usage-payload")
                    .debug_selector(|| "usage-payload".into())
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .p_3()
                    .font_family(crate::fonts::mono())
                    .text_size(px(11.))
                    .text_color(content(0.7))
                    .child(preview)
                    .into_any_element(),
            );
        }
        if self.usage_unsaved {
            rows.push(crate::settings::widgets::note(
                "Your choice could not be saved. Check that the app's data folder can be written.",
            ));
        }
        vec![self.group(Some("usage"), true, "Usage statistics", None, None, rows)]
    }
}
