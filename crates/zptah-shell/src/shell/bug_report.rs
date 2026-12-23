//! Help > Report a Bug…: one dialog that gathers the report (what happened, version, platform,
//! the screen, recent warnings) and sends it where the user chooses. The text is built and
//! scrubbed by `monocode_core::bug_report`; this file is only the dialog and the two destinations.
//!
//! - GitHub: opens the prefilled issue form in the browser and copies the whole report. The
//!   repository is public, so the dialog says so; nothing is sent until the user submits there.
//! - A Mono: opens that Mono's chat with the report in the composer. It is never sent for the
//!   user: they read it and press Send.
use super::*;
use monocode_core::bug_report::{BugReport, PUBLIC_WARNING, ReportInput};

// The app log is only kept off macOS (macOS uses `native_log`), so only those builds read it.
#[cfg(not(target_os = "macos"))]
const LOG_BYTES: usize = 24 * 1024;

pub(super) struct BugReportDialog {
    input: Entity<input::Input>,
    include_logs: bool,
    /// The app log's tail, read once when the dialog opens (not on every repaint).
    logs: String,
    /// The Mono that "Send to a Mono" opens.
    mono: Option<String>,
    _events: Vec<Subscription>,
}

impl Shell {
    pub(super) fn open_bug_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_preview(cx);
        let input = cx.new(|cx| {
            input::Input::multiline_field(
                "What went wrong",
                "What did you do, what happened, what did you expect?",
                cx,
            )
        });
        let events = vec![cx.subscribe(&input, |_, _, _: &input::Changed, cx| cx.notify())];
        window.focus(&input.read(cx).focus_handle(cx), cx);
        let mono = self
            .monos
            .as_ref()
            .and_then(|monos| monos.read(cx).ask_mono_default());
        // macOS logs frame stalls through `native_log`, not `app_log`, which is not built there.
        #[cfg(target_os = "macos")]
        let logs = String::new();
        #[cfg(not(target_os = "macos"))]
        let logs = crate::app_log::recent(LOG_BYTES);
        self.bug_report = Some(BugReportDialog {
            input,
            include_logs: true,
            logs,
            mono,
            _events: events,
        });
        cx.notify();
    }

    pub(super) fn close_bug_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bug_report.take().is_some() {
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// The scrubbed report for what the dialog shows now.
    fn compose_bug_report(&self, cx: &App) -> Option<BugReport> {
        let dialog = self.bug_report.as_ref()?;
        let description = dialog.input.read(cx).content.to_string();
        let logs = if dialog.include_logs {
            dialog.logs.as_str()
        } else {
            ""
        };
        let version = format!(
            "{} ({})",
            crate::notifications::updater::version(),
            std::env::consts::ARCH
        );
        // Windows sets USERPROFILE, not HOME; `scrub` also finds home folders by pattern.
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok();
        Some(BugReport::compose(&ReportInput {
            app_version: &version,
            os: match std::env::consts::OS {
                "macos" => "macOS",
                "windows" => "Windows",
                _ => "Linux",
            },
            os_version: "",
            screen: if self.settings.is_some() {
                "Settings"
            } else if self.mono_active(cx) {
                "Mono chat"
            } else {
                "Session workspace"
            },
            description: &description,
            logs,
            home: home.as_deref(),
        }))
    }

    pub(super) fn report_bug_to_github(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(report) = self.compose_bug_report(cx) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(report.markdown()));
        cx.open_url(&report.github_url());
        self.close_bug_report(window, cx);
    }

    pub(super) fn report_bug_to_mono(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mono) = self.bug_report.as_ref().and_then(|d| d.mono.clone()) else {
            return;
        };
        let Some(report) = self.compose_bug_report(cx) else {
            return;
        };
        let Some(monos) = self.monos.clone() else {
            return;
        };
        self.close_bug_report(window, cx);
        let message = report.mono_message();
        monos.update(cx, |monos, cx| {
            monos.prefill_mono_draft(&mono, &message, window, cx)
        });
    }

    pub(super) fn bug_report_modal(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.bug_report.as_ref()?;
        let viewport = window.viewport_size();
        let width = 440f32.min(viewport.width.as_f32() - 24.);
        let weak = cx.weak_entity();
        let monos: Vec<(String, String)> = self
            .monos
            .as_ref()
            .map(|monos| {
                monos
                    .read(cx)
                    .roster
                    .monos
                    .iter()
                    .map(|mono| (mono.id.clone(), mono.label()))
                    .collect()
            })
            .unwrap_or_default();
        let can_send_to_mono = dialog.mono.is_some() && !monos.is_empty();
        let preview = self
            .compose_bug_report(cx)
            .map(|report| report.markdown())
            .unwrap_or_default();
        let field = div()
            .px(px(10.))
            .py(px(6.))
            .rounded_md()
            .border_1()
            .border_color(content(0.1))
            .bg(content(0.05))
            .text_size(px(13.))
            .text_color(content(1.))
            .child(dialog.input.clone());
        let mut mono_rows = div()
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(120.))
            .id("bug-report-monos")
            .overflow_y_scroll();
        for (index, (id, label)) in monos.iter().enumerate() {
            let selected = dialog.mono.as_deref() == Some(id.as_str());
            let id = id.clone();
            mono_rows = mono_rows.child(
                crate::modal::radio_row_numbered(
                    "bug-mono",
                    index,
                    selected,
                    false,
                    label.clone(),
                    Vec::new(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(dialog) = &mut this.bug_report {
                        dialog.mono = Some(id.clone());
                        cx.notify();
                    }
                })),
            );
        }
        Some(
            div()
                .absolute()
                .size_full()
                .child(crate::modal::scrim("bug-report-scrim"))
                .child(
                    popover("bug-report-modal", Anchor::Center)
                        .modal_surface(self.workspace.boxy_layout())
                        .width(width)
                        .gap(0.)
                        .priority(60)
                        .on_dismiss(move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.close_bug_report(window, cx));
                        })
                        .child(
                            div()
                                .id("bug-report-dialog")
                                .debug_selector(|| "bug-report-dialog".into())
                                .role(Role::Dialog)
                                .aria_label("Report a bug")
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .text_size(px(12.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(content(1.))
                                        .child("Report a bug"),
                                )
                                .child(field)
                                // macOS keeps no app log to attach, so it offers no toggle.
                                .when(!cfg!(target_os = "macos"), |d| {
                                d.child(
                                    crate::modal::check_row(
                                        "bug-report-logs",
                                        dialog.include_logs,
                                        false,
                                        "Include recent warnings from the app log",
                                        vec![
                                            "Version, platform and screen are always included. Tokens, e-mail addresses and your home folder are removed."
                                                .to_string(),
                                        ],
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(dialog) = &mut this.bug_report {
                                            dialog.include_logs = !dialog.include_logs;
                                            cx.notify();
                                        }
                                    })),
                                )
                                })
                                .when(!monos.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(content(0.8))
                                                    .child("Mono to send it to"),
                                            )
                                            .child(mono_rows),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(content(0.8))
                                                .child("What will be sent"),
                                        )
                                        .child(
                                            div()
                                                .id("bug-report-preview")
                                                .debug_selector(|| "bug-report-preview".into())
                                                .max_h(px(160.))
                                                .overflow_y_scroll()
                                                .px(px(8.))
                                                .py(px(6.))
                                                .rounded_md()
                                                .bg(content(0.05))
                                                .text_size(px(11.))
                                                .line_height(px(15.))
                                                .text_color(content(0.7))
                                                .child(preview),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(content(0.45))
                                                .child(
                                                    "This is the redacted text. It is copied to your clipboard; the GitHub form gets the same, with long logs shortened.",
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("bug-report-public-warning")
                                        .debug_selector(|| "bug-report-public-warning".into())
                                        .role(Role::Alert)
                                        .text_size(px(11.))
                                        .text_color(content(0.55))
                                        .child(PUBLIC_WARNING),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .gap_2()
                                        .child(
                                            crate::modal::ghost_button("bug-report-cancel", "Cancel")
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.close_bug_report(window, cx)
                                                })),
                                        )
                                        .child(
                                            crate::modal::ghost_button(
                                                "bug-report-github",
                                                "Open GitHub issue",
                                            )
                                            .debug_selector(|| "bug-report-github".into())
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.report_bug_to_github(window, cx)
                                            })),
                                        )
                                        .child(
                                            crate::modal::disabled(
                                                crate::modal::primary_button(
                                                    "bug-report-mono",
                                                    "Send to Mono",
                                                )
                                                .debug_selector(|| "bug-report-mono".into()),
                                                !can_send_to_mono,
                                            )
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.report_bug_to_mono(window, cx)
                                            })),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};

    fn fake_token() -> String {
        format!("{}{}", "ghp_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8")
    }

    #[gpui::test]
    fn the_dialog_keeps_its_buttons_inside_and_warns_that_github_is_public(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            crate::shell::bind_keys(cx);
            crate::input::bind(cx);
            crate::popover::bind(cx);
        });
        let (window, _, _) = crate::shell::tests::window(cx);
        window
            .update(cx, |shell, w, cx| shell.open_bug_report(w, cx))
            .unwrap();
        cx.run_until_parked();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        let dialog = visual.debug_bounds("bug-report-dialog").unwrap();
        for button in ["bug-report-github", "bug-report-mono"] {
            let bounds = visual.debug_bounds(button).unwrap();
            assert!(
                bounds.right() <= dialog.right() - px(16.),
                "{button} at {bounds:?} overflows the dialog at {dialog:?}"
            );
        }
        assert!(visual.debug_bounds("bug-report-public-warning").is_some());
    }

    #[gpui::test]
    fn the_preview_shows_the_redacted_report_before_the_buttons(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::shell::bind_keys(cx);
            crate::input::bind(cx);
            crate::popover::bind(cx);
        });
        let (window, _, _) = crate::shell::tests::window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.open_bug_report(w, cx);
                let text = format!("Sidebar is empty, token {}", fake_token());
                shell
                    .bug_report
                    .as_ref()
                    .unwrap()
                    .input
                    .update(cx, |input, cx| input.set_text(text, cx));
            })
            .unwrap();
        cx.run_until_parked();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        let preview = visual.debug_bounds("bug-report-preview").unwrap();
        let github = visual.debug_bounds("bug-report-github").unwrap();
        assert!(
            preview.bottom() <= github.top(),
            "the preview {preview:?} sits above the GitHub button {github:?}"
        );
        // The text the preview shows is the report that is sent, and it is scrubbed.
        window
            .update(visual, |shell, _, cx| {
                let shown = shell.compose_bug_report(cx).unwrap().markdown();
                assert!(shown.contains("Sidebar is empty"));
                assert!(!shown.contains("a1B2c3D4"), "{shown}");
            })
            .unwrap();
    }

    #[gpui::test]
    fn filing_on_github_copies_a_scrubbed_report_and_closes_the_dialog(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::shell::bind_keys(cx);
            crate::input::bind(cx);
            crate::popover::bind(cx);
        });
        let (window, _, _) = crate::shell::tests::window(cx);
        let token = fake_token();
        window
            .update(cx, |shell, w, cx| {
                shell.open_bug_report(w, cx);
                let text = format!("Sidebar is empty, token {token}");
                shell
                    .bug_report
                    .as_ref()
                    .unwrap()
                    .input
                    .update(cx, |input, cx| input.set_text(text, cx));
                shell.report_bug_to_github(w, cx);
                assert!(shell.bug_report.is_none(), "the dialog closes");
            })
            .unwrap();
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap();
        assert!(copied.contains("Sidebar is empty"));
        assert!(
            !copied.contains("a1B2c3D4"),
            "the token must not be copied: {copied}"
        );
    }
}
