//! The context meter of a session and what sits behind it: how close the conversation is to the
//! size where Claude Code compacts it, the choice of that size (400K or 1M), and the
//! "Compact now" and "New session with summary" buttons.
use super::*;
use gpui::{App, Div, Stateful};
use monocode_core::{
    context::{CompactWindow, Meter},
    provider,
    response::{Target, TransferKind},
};

/// Below this share of the compact threshold the popover says there is plenty of room.
const PLENTY_OF_ROOM: f32 = 0.6;
/// From this share on the meter turns amber and the popover suggests compacting.
const GETTING_FULL: f32 = 0.8;

impl Conversation {
    /// The app-wide default of the compact window (Settings > Advanced).
    fn app_compact_window(cx: &App) -> CompactWindow {
        cx.try_global::<crate::prefs::Preferences>()
            .map(|prefs| prefs.compact_window)
            .unwrap_or_default()
    }
    /// Where this conversation compacts: its own choice, else its Mono's, else the app default.
    pub(super) fn compact_window(&self, cx: &App) -> CompactWindow {
        self.settings
            .compact_window_or(Self::app_compact_window(cx))
    }
    /// The meter against the compact threshold, once the window is known.
    pub(super) fn context_meter_state(&self, cx: &App) -> Option<Meter> {
        self.context?.meter(
            Kind::from_id(&self.summary.provider),
            self.compact_window(cx),
        )
    }
    /// The environment of a launch: the app's own and, for Claude, the compact window.
    pub(super) fn extend_launch_environment(&self, settings: &mut Settings, kind: Kind, cx: &App) {
        settings.environment.extend(self.app_environment.clone());
        settings.apply_compact_window(kind, Self::app_compact_window(cx));
    }
    /// The app's own backstop for Claude's auto-compact. Claude Code compacts on its own near the
    /// chosen window, but only while its auto-compact is on: `autoCompactEnabled: false` (its
    /// `/config` toggle) or `DISABLE_AUTO_COMPACT` turns it off whatever the window says, and the
    /// conversation then grows past the threshold the meter shows. So when a turn ends at or above
    /// that threshold with nothing queued, this does what the Compact now button does: a Mono
    /// (not the Chief) asks its manager, which writes the checkpoint first; everything else
    /// compacts at once. Nothing starts while a Compact now is already in progress.
    pub(super) fn auto_compact_if_over(&mut self, cx: &mut Context<Self>) {
        let kind = Kind::from_id(&self.summary.provider);
        if self.status != "Ready"
            || self.compact_phase.is_some()
            || self.compact_unavailable().is_some()
        {
            return;
        }
        let Some(used) =
            auto_compact_due(kind, self.context_meter_state(cx), self.auto_compact_tried)
        else {
            return;
        };
        self.auto_compact_tried = Some(used);
        self.compact_like_the_button(cx);
    }
    /// Compact now: a Mono (not the Chief) writes its checkpoint first (the manager asks, then
    /// calls `compact_now`); the Chief and sessions compact at once.
    fn compact_like_the_button(&mut self, cx: &mut Context<Self>) {
        if self
            .settings
            .mono
            .as_ref()
            .is_some_and(|mono| !mono.is_chief())
        {
            cx.emit(CompactRequested);
        } else {
            self.compact_context(cx);
        }
    }
    /// What the end of a turn does after the queue has been pumped (the run loop calls this when
    /// a turn finishes).
    pub(super) fn after_turn_finished(&mut self, stopping: bool, cx: &mut Context<Self>) {
        if !stopping {
            self.auto_compact_if_over(cx);
        }
    }
    /// Test hook: a finished turn that reported `used` of a `window` context, as the run loop
    /// ends it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn finish_turn_with_context_for_test(
        &mut self,
        status: &str,
        stopping: bool,
        used: u64,
        window: u64,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        self.stopping = false;
        self.status = status.into();
        self.context = Some(monocode_core::context::Usage {
            used,
            window: Some(window),
        });
        self.after_turn_finished(stopping, cx);
    }
    /// Why Compact now cannot run right now, in a short sentence.
    pub(super) fn compact_unavailable(&self) -> Option<&'static str> {
        let kind = Kind::from_id(&self.summary.provider);
        if !provider::supports_compact(kind) {
            return Some("This harness does not support compacting.");
        }
        if self.summary.provider_id.is_none() {
            return Some("Send a message before compacting.");
        }
        if self.busy || self.stopping || !self.follow_ups.state.messages.is_empty() {
            return Some("Wait for the current turn and queued messages.");
        }
        if self.needs_approval() || !self.questions.is_empty() {
            return Some("Answer the pending question first.");
        }
        if self.settings.worktree_removed || self.preparing_worktree || !self.loaded {
            return Some("The session is not ready yet.");
        }
        None
    }
    /// Starts a new session that carries a brief of this one (the same path as the Handoff of a
    /// response), on the same model.
    pub(super) fn new_session_with_summary(&mut self, cx: &mut Context<Self>) {
        if self.settings.mono.is_some() {
            return;
        }
        let rows = self.transcript.read(cx).history_rows().to_vec();
        if rows.is_empty() {
            return;
        }
        let provider = self.summary.provider.clone();
        cx.emit(Transfer {
            kind: TransferKind::Handoff,
            target: Target {
                provider: provider.clone(),
                model: self.model.clone(),
                effort: self.settings.effort.clone(),
                settings: self.settings.model_settings.clone(),
            },
            from: provider,
            turn: Vec::new(),
            through: rows,
            cwd: self.summary.cwd.clone(),
            title: self.summary.title.clone(),
            settings: self.settings.clone(),
        });
    }
    /// Compacts the context now, with the checks of the `/compact` command.
    pub fn compact_now(&mut self, cx: &mut Context<Self>) {
        self.compact_context(cx);
    }
    /// Shows (or, with `None`, hides) what Compact now is doing for a Mono's chat.
    pub fn set_compact_phase(&mut self, phase: Option<&'static str>, cx: &mut Context<Self>) {
        if self.compact_phase != phase {
            self.compact_phase = phase;
            cx.notify();
        }
    }
    /// The phase shown now; read by the mobile catalog and the tests.
    pub fn compact_phase(&self) -> Option<&'static str> {
        self.compact_phase
    }
    /// Saves a choice of compact window for this conversation; it applies on the next turn.
    fn choose_compact_window(&mut self, choice: Option<CompactWindow>, cx: &mut Context<Self>) {
        if self.settings.compact_window == choice {
            return;
        }
        self.settings.compact_window = choice;
        self.save_settings(cx);
        cx.notify();
    }
    /// "88% context used" and the line below it.
    fn context_text(&self, meter: Option<Meter>) -> (String, Option<String>) {
        let headline = meter
            .map(|meter| format!("{:.0}% context used", meter.ratio() * 100.))
            .unwrap_or_else(|| "No context used yet".into());
        (headline, meter.map(Meter::detail))
    }
    /// The meter of the composer toolbar: a ring that opens the popover on click and shows the
    /// same facts as a tooltip on hover. `handoff` adds "New session with summary" (never for a Mono's chat).
    pub(super) fn context_meter_button(
        &self,
        id: &'static str,
        ring_size: f32,
        handoff: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let meter = self.context_meter_state(cx);
        let ratio = meter.map(Meter::ratio);
        let (headline, detail) = self.context_text(meter);
        let weak = cx.entity().downgrade();
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(format!(
                "{headline}{}",
                detail
                    .as_ref()
                    .map(|s| format!(", {s}"))
                    .unwrap_or_default()
            ))
            .aria_expanded(self.context_open)
            .flex_shrink_0()
            .size(px(ring_size))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .hover(|s| s.bg(content(0.08)))
            .child(self.context_anchor.probe())
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.context_hovered = *hovered;
                cx.notify();
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.context_open = !this.context_open;
                cx.notify();
            }))
            .child(crate::context_meter::ring(ratio.unwrap_or(0.)))
            .when(self.context_open, |d| {
                d.child(
                    popover(
                        SharedString::from(format!("{id}-popover")),
                        Anchor::Slot(self.context_anchor.clone()),
                    )
                    .side(Side::Top)
                    .align(Align::End)
                    .width(264.)
                    .padding(12.)
                    .on_dismiss(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.context_open = false;
                            cx.notify();
                        });
                    })
                    .child(self.context_panel(meter, handoff, cx)),
                )
            })
            .when(self.context_hovered && !self.context_open, |d| {
                d.child(
                    popover(
                        SharedString::from(format!("{id}-tooltip")),
                        Anchor::Slot(self.context_anchor.clone()),
                    )
                    .side(Side::Top)
                    .align(Align::End)
                    .max_width(260.)
                    .padding(10.)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(content(1.))
                            .child(headline.clone())
                            .when_some(detail.clone(), |d, detail| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(content(0.5))
                                        .child(detail),
                                )
                            })
                            .when_some(meter, |d, meter| {
                                d.child(crate::context_meter::bar(
                                    meter.used as f32 / meter.max.max(1) as f32,
                                    meter.tick(),
                                    meter.ratio() >= GETTING_FULL,
                                ))
                            }),
                    ),
                )
            })
    }
    /// The body of the popover.
    fn context_panel(
        &self,
        meter: Option<Meter>,
        handoff: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (headline, detail) = self.context_text(meter);
        let ratio = meter.map(Meter::ratio);
        let hint = match ratio {
            Some(r) if r >= GETTING_FULL => Some((
                "Getting close to compaction. Compact now, or start a new session with a summary.",
                true,
            )),
            Some(r) if r < PLENTY_OF_ROOM => Some(("You have plenty of room.", false)),
            _ => None,
        };
        let claude = Kind::from_id(&self.summary.provider) == Kind::Claude;
        let choice = self.compact_window(cx);
        let own = self.settings.compact_window;
        let blocked = self.compact_unavailable();
        let action = |id: &'static str, label: &'static str, reason: Option<&'static str>| {
            let disabled = reason.is_some();
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Button)
                .aria_label(label)
                .when_some(reason, |d, reason| d.aria_description(reason))
                .px(px(10.))
                .py(px(5.))
                .rounded_md()
                .border_1()
                .border_color(content(0.1))
                .text_size(px(12.))
                .text_color(content(if disabled { 0.35 } else { 0.9 }))
                .when(!disabled, |d| d.hover(|s| s.bg(content(0.06))))
                .child(label)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(content(1.))
            .child(div().child(headline))
            .when_some(detail, |d, detail| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .text_color(content(0.5))
                        .child(detail),
                )
            })
            .when_some(meter, |d, meter| {
                d.child(crate::context_meter::bar(
                    meter.used as f32 / meter.max.max(1) as f32,
                    meter.tick(),
                    meter.ratio() >= GETTING_FULL,
                ))
            })
            .when_some(hint, |d, (text, warn)| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .text_color(if warn {
                            gpui::rgb(0xfbbf24).into()
                        } else {
                            content(0.5)
                        })
                        .child(text),
                )
            })
            .when(claude, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(content(0.5))
                                .child("Compact at"),
                        )
                        .children(
                            [CompactWindow::Standard, CompactWindow::Full]
                                .into_iter()
                                .map(|window| {
                                    let selected = choice == window;
                                    let id: &'static str = match window {
                                        CompactWindow::Standard => "compact-window-standard",
                                        CompactWindow::Full => "compact-window-full",
                                    };
                                    div()
                                        .id(id)
                                        .debug_selector(move || id.into())
                                        .role(Role::Button)
                                        .aria_label(format!("Compact at {}", window.label()))
                                        .aria_selected(selected)
                                        .px(px(8.))
                                        .py(px(2.))
                                        .rounded_md()
                                        .border_1()
                                        .border_color(content(if selected { 0.2 } else { 0.06 }))
                                        .when(selected, |d| {
                                            d.bg(content(0.08)).text_color(content(1.))
                                        })
                                        .when(!selected, |d| {
                                            d.text_color(content(0.55))
                                                .hover(|s| s.bg(content(0.05)))
                                        })
                                        .child(window.label())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.choose_compact_window(Some(window), cx);
                                        }))
                                }),
                        ),
                )
            })
            .when(claude && own.is_some(), |d| {
                d.child(
                    div()
                        .id("compact-window-default")
                        .debug_selector(|| "compact-window-default".into())
                        .role(Role::Button)
                        .aria_label("Use the default compact window")
                        .text_size(px(11.))
                        .text_color(content(0.5))
                        .hover(|s| s.text_color(content(0.8)))
                        .child("Use the Mono or app default")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.choose_compact_window(None, cx);
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        action("compact-now", "Compact now", blocked).on_click(cx.listener(
                            |this, _, _, cx| {
                                if this.compact_unavailable().is_none() {
                                    this.context_open = false;
                                    this.compact_like_the_button(cx);
                                    cx.notify();
                                }
                            },
                        )),
                    )
                    .when_some(blocked, |d, reason| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(content(0.45))
                                .child(reason),
                        )
                    })
                    .when(handoff, |d| {
                        d.child(
                            action(
                                "new-session-with-summary",
                                "New session with summary",
                                (self.summary.provider_id.is_none() || self.busy).then_some(
                                    "Send a message first, and wait for the turn to end.",
                                ),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.summary.provider_id.is_some() && !this.busy {
                                    this.context_open = false;
                                    this.new_session_with_summary(cx);
                                }
                            })),
                        )
                    }),
            )
            .into_any_element()
    }
}

/// The context size to compact at when a finished Claude turn sits at or above its compact
/// threshold, unless the app already tried at that very size (a failed compaction or one that
/// left the conversation as large must not repeat after every turn).
fn auto_compact_due(kind: Kind, meter: Option<Meter>, tried: Option<u64>) -> Option<u64> {
    let meter = meter?;
    (kind == Kind::Claude && meter.threshold > 0 && meter.used >= meter.threshold)
        .then_some(meter.used)
        .filter(|used| tried != Some(*used))
}

#[cfg(test)]
mod auto_compact_tests {
    use super::*;

    fn meter(used: u64) -> Option<Meter> {
        Some(Meter {
            used,
            threshold: 400_000,
            max: 1_000_000,
        })
    }

    #[test]
    fn a_claude_turn_ending_past_the_threshold_compacts() {
        assert_eq!(
            auto_compact_due(Kind::Claude, meter(523_000), None),
            Some(523_000)
        );
        assert_eq!(
            auto_compact_due(Kind::Claude, meter(400_000), None),
            Some(400_000)
        );
    }

    #[test]
    fn below_the_threshold_or_unknown_window_does_nothing() {
        assert_eq!(auto_compact_due(Kind::Claude, meter(367_000), None), None);
        assert_eq!(auto_compact_due(Kind::Claude, None, None), None);
    }

    #[test]
    fn other_harnesses_are_left_to_themselves() {
        assert_eq!(auto_compact_due(Kind::Codex, meter(523_000), None), None);
    }

    #[test]
    fn the_same_size_is_not_retried_but_a_larger_one_is() {
        assert_eq!(
            auto_compact_due(Kind::Claude, meter(523_000), Some(523_000)),
            None
        );
        assert_eq!(
            auto_compact_due(Kind::Claude, meter(530_000), Some(523_000)),
            Some(530_000)
        );
    }

    fn claude_session(cx: &mut gpui::TestAppContext) -> gpui::WindowHandle<Conversation> {
        let store = monocode_core::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        // A folder that does not exist, so a started compaction can never launch a real CLI.
        let mut summary = store
            .create("claude", "/missing/auto-compact-project")
            .unwrap();
        summary.provider_id = Some("claude-session".into());
        cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| {
                    let mut view = Conversation::new(
                        summary,
                        std::sync::Arc::new(std::sync::Mutex::new(store)),
                        cx,
                    );
                    view.loaded = true;
                    view
                })
            })
            .unwrap()
        })
    }

    /// The compaction row and busy state `compact_context` sets before it launches anything.
    fn compacting(view: &Conversation) -> bool {
        view.busy
    }

    #[gpui::test]
    fn a_session_turn_that_ends_over_the_threshold_starts_one_compaction(
        cx: &mut gpui::TestAppContext,
    ) {
        let window = claude_session(cx);
        window
            .update(cx, |view, _, cx| {
                view.finish_turn_with_context_for_test("Ready", false, 523_000, 1_000_000, cx);
                assert!(compacting(view), "the backstop starts Compact now");
                assert_eq!(view.auto_compact_tried, Some(523_000));
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_stopped_failed_or_under_threshold_turn_does_not_compact(cx: &mut gpui::TestAppContext) {
        let window = claude_session(cx);
        window
            .update(cx, |view, _, cx| {
                view.finish_turn_with_context_for_test("Ready", true, 523_000, 1_000_000, cx);
                assert!(!compacting(view), "a stopped turn");
                view.finish_turn_with_context_for_test(
                    "Rate limited",
                    false,
                    523_000,
                    1_000_000,
                    cx,
                );
                assert!(!compacting(view), "a turn that did not end Ready");
                view.finish_turn_with_context_for_test("Ready", false, 367_000, 1_000_000, cx);
                assert!(!compacting(view), "below the threshold");
                assert_eq!(view.auto_compact_tried, None);
            })
            .unwrap();
    }

    #[gpui::test]
    fn no_backstop_while_compact_now_is_already_running(cx: &mut gpui::TestAppContext) {
        let window = claude_session(cx);
        window
            .update(cx, |view, _, cx| {
                view.compact_phase = Some("Saving checkpoint…");
                view.finish_turn_with_context_for_test("Ready", false, 523_000, 1_000_000, cx);
                assert!(!compacting(view));
                assert_eq!(view.auto_compact_tried, None);
            })
            .unwrap();
    }
}
