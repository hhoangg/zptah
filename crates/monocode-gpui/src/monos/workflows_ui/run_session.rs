//! The session of a step, shown beside the canvas in Runs mode. A click on a session card that has
//! started opens the session's own chat view (or its own terminal pane) in the right column in
//! place of the inspector. The view is the shell's entity for that session, drawn the way the Mono
//! panel draws one; nothing is copied. A bar over it names the step and offers what the step
//! allows: Continue and Fail step while it waits for the user.
use super::super::scheduler::duration;
use super::super::*;
use super::run_model::{Took, details_of, node_key_of_session, session_name, step_session};
use crate::modal::{disabled, ghost_button, primary_button};
use gpui::{CursorStyle, FontWeight};
use monocode_core::mono::workflows::run_graph_model::RunNodeStatus;
use monocode_core::time::now_ms;

/// The column's width until the user drags it, and the range a drag keeps it in.
pub(super) const SESSION_W: f32 = 580.;
pub(super) const SESSION_W_MIN: f32 = 420.;
pub(super) const SESSION_W_MAX: f32 = 900.;
const WIDTH_KEY: &str = "native-workflow-session-width";

/// The session the column shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ShownSession {
    /// The card (node run key) it was opened from.
    pub key: String,
    /// The persisted id run files hold.
    pub persisted: String,
    /// The shell's id for it.
    pub local: i64,
    /// The column follows the card: a loop that starts the node in a new session moves it along.
    /// A session opened from a finished round or an earlier attempt stays as it is.
    pub follow: bool,
}

/// A request from the app to show a step's session once its run is on the page.
#[derive(Clone, Debug)]
pub(super) struct StepTarget {
    pub run_id: String,
    pub persisted: String,
    pub local: i64,
}

/// What the column keeps beyond the page's run.
#[derive(Default)]
pub(super) struct SessionColumn {
    /// The width the user dragged it to, once read.
    pub width: Option<f32>,
    /// A drag in progress: the pointer's x and the width it started from.
    pub resize: Option<(f32, f32)>,
    /// A session to show as soon as its run is loaded.
    pub pending: Option<StepTarget>,
}

impl SessionColumn {
    pub(super) fn width(&self) -> f32 {
        self.width
            .unwrap_or(SESSION_W)
            .clamp(SESSION_W_MIN, SESSION_W_MAX)
    }
}

/// The width a drag from `start` (pointer x) with the column at `from` gives at pointer `x`. The
/// column is on the right, so dragging left widens it.
pub(super) fn dragged_width(from: f32, start: f32, x: f32) -> f32 {
    (from + start - x).clamp(SESSION_W_MIN, SESSION_W_MAX)
}

impl Monos {
    /// The session the Workflows board shows now, which the shell counts as on screen (so its
    /// history is not trimmed while watched) and keeps a terminal step's CLI alive for.
    pub(crate) fn workflow_hosted_session(&self) -> Option<i64> {
        if !self.wf.open || self.wf.focus_canvas {
            return None;
        }
        let Some(WfRoute::Run(workflow, run)) = &self.wf.route else {
            return None;
        };
        let page = &self.wf.run;
        if page.key.as_ref() != Some(&(workflow.clone(), run.clone())) {
            return None;
        }
        page.shown.as_ref().map(|shown| shown.local)
    }

    /// The shell's id for a persisted session id.
    pub(super) fn run_local_session(
        &mut self,
        persisted: &str,
        cx: &mut Context<Self>,
    ) -> Option<i64> {
        let workflows = self.workflows_entity.as_ref()?.upgrade()?;
        workflows.update(cx, |w, _| w.workflow_local_id(persisted))
    }

    /// Opens the session of card `key` in the column.
    pub(super) fn run_show_session(
        &mut self,
        key: &str,
        persisted: String,
        follow: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(local) = self.run_local_session(&persisted, cx) else {
            // Nothing of the previous card's session stays: the column closes, and with it the
            // follow that would look the store up again on the next look.
            self.wf.run.shown = None;
            self.workflow_said(Some("Could not open this session.".into()), true, cx);
            return;
        };
        self.wf.run.shown = Some(ShownSession {
            key: key.to_owned(),
            persisted,
            local,
            follow,
        });
        cx.notify();
    }

    /// A card was picked: a session card that has started opens its session, any other card shows
    /// the inspector.
    pub(super) fn run_pick_card(&mut self, key: &str, cx: &mut Context<Self>) {
        let session = self
            .wf
            .run
            .run
            .as_ref()
            .and_then(|run| step_session(run, key));
        match session {
            Some(persisted) => self.run_show_session(key, persisted, true, cx),
            None => self.wf.run.shown = None,
        }
    }

    /// Esc or the close button: back to the inspector.
    pub(crate) fn run_close_session(&mut self, cx: &mut Context<Self>) {
        if self.wf.run.shown.take().is_some() {
            cx.notify();
        }
    }

    /// Whether Esc would close a session now.
    pub(crate) fn run_session_open(&self) -> bool {
        self.wf.open
            && matches!(self.wf.route, Some(WfRoute::Run(..)))
            && self.wf.run.shown.is_some()
    }

    /// The app asks to show a step's session: the board opens on its run, the card is selected and
    /// the session is shown as soon as the run is read.
    pub(crate) fn workflow_show_step(
        &mut self,
        workflow: &str,
        run: &str,
        persisted: &str,
        local: i64,
        cx: &mut Context<Self>,
    ) {
        self.wf.session_col.pending = Some(StepTarget {
            run_id: run.to_owned(),
            persisted: persisted.to_owned(),
            local,
        });
        self.open_workflow_route(WfRoute::Run(workflow.to_owned(), run.to_owned()), cx);
    }

    /// Keeps the column right after the run changed: serves a pending request of the app, follows
    /// the card's session, and closes the column when its card has none any more.
    pub(super) fn run_shown_sync(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.wf.session_col.pending.clone() {
            let page = &self.wf.run;
            let found = page
                .run
                .as_ref()
                .filter(|run| run.id == target.run_id)
                .and_then(|run| {
                    node_key_of_session(run, &target.persisted).map(|key| {
                        (
                            step_session(run, &key).as_ref() == Some(&target.persisted),
                            key,
                        )
                    })
                });
            if let Some((follow, key)) = found {
                self.wf.session_col.pending = None;
                self.wf.run.picked = Some(key.clone());
                self.wf.run.shown = Some(ShownSession {
                    key,
                    persisted: target.persisted,
                    local: target.local,
                    follow,
                });
            } else if page.loaded && page.key.as_ref().is_some_and(|k| k.1 == target.run_id) {
                // The run is read and does not have it: nothing more to wait for.
                self.wf.session_col.pending = None;
            }
        }
        let Some(shown) = self.wf.run.shown.clone() else {
            return;
        };
        let current = self
            .wf
            .run
            .run
            .as_ref()
            .map(|run| step_session(run, &shown.key));
        match current {
            None => self.wf.run.shown = None,
            Some(_) if !shown.follow => {}
            Some(None) => self.wf.run.shown = None,
            Some(Some(persisted)) if persisted == shown.persisted => {}
            Some(Some(persisted)) => self.run_show_session(&shown.key, persisted, true, cx),
        }
    }

    /// Reads the width the user left the column at, off the UI thread.
    pub(super) fn run_session_width_read(&mut self, cx: &mut Context<Self>) {
        if self.wf.session_col.width.is_some() {
            return;
        }
        let store = self.store.clone();
        let task = cx.background_executor().spawn(async move {
            locked(&store)
                .ok()
                .and_then(|db| db.setting(WIDTH_KEY).ok().flatten())
                .and_then(|text| text.parse::<f32>().ok())
        });
        cx.spawn(async move |this, cx| {
            if let Some(width) = task.await {
                let _ = this.update(cx, |this, cx| {
                    // A drag made before the read came back is the newer choice.
                    if this.wf.session_col.width.is_none() {
                        this.wf.session_col.width = Some(width);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn run_session_width_save(&self, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let width = self.wf.session_col.width();
        cx.background_executor()
            .spawn(async move {
                let _ =
                    locked(&store).and_then(|db| db.save_setting(WIDTH_KEY, &width.to_string()));
            })
            .detach();
    }

    /// Follows a width drag; the page's mouse handlers call these.
    pub(super) fn run_session_drag(&mut self, x: f32, cx: &mut Context<Self>) {
        if let Some((start, from)) = self.wf.session_col.resize {
            self.wf.session_col.width = Some(dragged_width(from, start, x));
            cx.notify();
        }
    }

    pub(super) fn run_session_drop(&mut self, cx: &mut Context<Self>) {
        if self.wf.session_col.resize.take().is_some() {
            self.run_session_width_save(cx);
            cx.notify();
        }
    }

    /// Stop step: the turn of the step's session stops, which fails the step as it does when the
    /// user stops it from the session itself; a terminal step ends with its CLI.
    fn run_stop_step(&mut self, persisted: &str, cx: &mut Context<Self>) {
        let Some(workflows) = self.workflows_entity.as_ref().and_then(|w| w.upgrade()) else {
            return;
        };
        if let Err(error) = workflows.update(cx, |w, cx| w.workflow_stop(persisted, cx)) {
            self.workflow_said(Some(error), true, cx);
        }
    }

    /// Continue or Fail step of a step that waits for the user, as the banner did.
    fn run_answer_wait(
        &mut self,
        local: i64,
        choice: crate::workflows::WaitChoice,
        cx: &mut Context<Self>,
    ) {
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |shell, cx| {
                shell.workflow_answer_wait(local, choice, cx)
            });
        }
    }

    /// The column: the step bar, the session's line and its view.
    pub(super) fn run_session_column(&mut self, color: u32, cx: &mut Context<Self>) -> AnyElement {
        let Some(shown) = self.wf.run.shown.clone() else {
            return div().into_any_element();
        };
        let local = shown.local;
        let width = self.wf.session_col.width();
        let owner = self.owner.upgrade();
        let line = owner
            .as_ref()
            .and_then(|owner| owner.read(cx).workflow_session_line(local, cx));
        let surface = owner
            .as_ref()
            .and_then(|owner| owner.update(cx, |o, cx| o.workflow_session_surface(local, cx)));
        let bar = self.session_step_bar(&shown, color, cx);
        div()
            .id("wf-session-column")
            .debug_selector(|| "wf-session-column".into())
            .relative()
            .w(px(width))
            .flex_shrink_0()
            .h_full()
            .border_l_1()
            .border_color(content(0.1))
            .bg(floating_fill())
            .flex()
            .flex_col()
            .child(bar)
            .children(line.map(|line| {
                div()
                    .id("wf-session-line")
                    .debug_selector(|| "wf-session-line".into())
                    .flex_shrink_0()
                    .h(px(24.))
                    .px_3()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(content(0.07))
                    .text_size(px(11.))
                    .text_color(content(0.45))
                    .truncate()
                    .child(line)
            }))
            .child(match surface {
                Some(surface) => div().flex_1().min_h_0().flex().flex_col().child(surface),
                None => div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(content(0.45))
                    .child("This session is not available."),
            })
            .child(
                div()
                    .id("wf-session-resize")
                    .debug_selector(|| "wf-session-resize".into())
                    .role(Role::Splitter)
                    .aria_label("Resize session")
                    .absolute()
                    .left(px(-3.))
                    .top_0()
                    .bottom_0()
                    .w(px(6.))
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            let width = this.wf.session_col.width();
                            if event.click_count == 2 {
                                this.wf.session_col.width = Some(SESSION_W);
                                this.run_session_width_save(cx);
                            } else {
                                this.wf.session_col.resize =
                                    Some((f32::from(event.position.x), width));
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }

    /// The bar over the session: zap, "<workflow> > <step>", how the step stands and what it
    /// allows, and close.
    fn session_step_bar(
        &mut self,
        shown: &ShownSession,
        color: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let local = shown.local;
        let now = now_ms();
        let run = self.wf.run.run.clone();
        let details = run.as_ref().and_then(|run| details_of(run, &shown.key));
        let title = match (&run, &details) {
            (Some(run), Some(d)) => format!("{} \u{203a} {}", run.definition.name, d.heading),
            _ => String::new(),
        };
        let name = run
            .as_ref()
            .and_then(|run| session_name(run, &shown.key, &shown.persisted));
        // Stop step: only while the step runs (a waiting step has Continue and Fail step).
        let running = details
            .as_ref()
            .is_some_and(|d| d.status == RunNodeStatus::Running)
            && run.as_ref().is_some_and(|r| {
                r.status == monocode_core::mono::workflows::model::RunStatus::Running
            });
        let stop_persisted = shown.persisted.clone();
        let status = details.as_ref().map(|d| {
            let took = match d.took {
                Took::Spent(ms) => Some(duration(ms)),
                Took::Since(start) => Some(duration(now.saturating_sub(start))),
                Took::None | Took::Unknown => None,
            };
            (d.status, d.status_label, took)
        });
        let wait = self
            .workflows_entity
            .as_ref()
            .and_then(|w| w.upgrade())
            .and_then(|w| w.read(cx).wait_banner(local));
        let turn_running = wait.as_ref().is_some_and(|w| w.turn_running);
        let answer = |choice: crate::workflows::WaitChoice| {
            cx.listener(move |this, _, _, cx| this.run_answer_wait(local, choice, cx))
        };
        div()
            .id("wf-session-bar")
            .debug_selector(|| "wf-session-bar".into())
            .role(Role::Group)
            .aria_label(SharedString::from(title.clone()))
            .flex_shrink_0()
            .h(px(40.))
            .px_3()
            .flex()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(content(0.1))
            .child(icon("zap", 14.).text_color(content(0.7)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(content(0.85))
                    .child(title),
            )
            .children(name.map(|name| {
                div()
                    .id("wf-session-name")
                    .debug_selector(|| "wf-session-name".into())
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(content(0.55))
                    .child(name)
            }))
            .children(status.map(|(state, label, took)| {
                let dot = match state {
                    RunNodeStatus::Running => rgb(color).into(),
                    RunNodeStatus::Done => gpui::Hsla::from(rgb(0x34d399)).opacity(0.8),
                    RunNodeStatus::Waiting => gpui::Hsla::from(rgb(0xfbbf24)).opacity(0.8),
                    RunNodeStatus::Failed => gpui::Hsla::from(rgb(0xef4444)).opacity(0.7),
                    _ => content(0.4),
                };
                let text = match took {
                    Some(took) => format!("{label} \u{b7} {took}"),
                    None => label.to_string(),
                };
                div()
                    .id("wf-session-status")
                    .debug_selector(|| "wf-session-status".into())
                    .flex_shrink_0()
                    .h(px(22.))
                    .px_2()
                    .rounded_full()
                    .bg(content(0.07))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(11.))
                    .text_color(content(0.7))
                    .child(div().size(px(6.)).rounded_full().bg(dot))
                    .child(text)
            }))
            .children(wait.as_ref().map(|_| {
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        disabled(
                            primary_button("wf-session-continue", "Continue")
                                .debug_selector(|| "wf-session-continue".into()),
                            turn_running,
                        )
                        .when(!turn_running, |b| {
                            b.on_click(answer(crate::workflows::WaitChoice::Continue))
                        }),
                    )
                    .child(
                        disabled(
                            ghost_button("wf-session-fail", "Fail step")
                                .debug_selector(|| "wf-session-fail".into()),
                            turn_running,
                        )
                        .when(!turn_running, |b| {
                            b.on_click(answer(crate::workflows::WaitChoice::Fail))
                        }),
                    )
            }))
            .children((running && wait.is_none()).then(|| {
                ghost_button("wf-session-stop", "Stop step")
                    .debug_selector(|| "wf-session-stop".into())
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.run_stop_step(&stop_persisted, cx)),
                    )
            }))
            .child(
                icon_button("wf-session-close", "Close session", "x")
                    .debug_selector(|| "wf-session-close".into())
                    .on_click(cx.listener(|this, _, _, cx| this.run_close_session(cx))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
impl Monos {
    /// A test shows `local` as the session of a started card, as a click would.
    pub(crate) fn test_show_step_session(&mut self, local: i64, cx: &mut Context<Self>) {
        self.wf.route = Some(WfRoute::Run("wf-test".into(), "run-1".into()));
        self.wf.run.key = Some(("wf-test".into(), "run-1".into()));
        self.wf.run.shown = Some(ShownSession {
            key: "dev|".into(),
            persisted: local.to_string(),
            local,
            follow: false,
        });
        cx.notify();
    }
}
