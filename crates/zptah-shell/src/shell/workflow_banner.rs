//! What a workflow step in "Wait for me" asks of the shell: the banner in the waiting session and
//! the "needs you" notice. The state itself lives in `Workflows`; the shell only draws and delivers.
use super::*;
use crate::modal::{disabled, ghost_button, primary_button};
use crate::workflows::WaitBanner;

#[cfg(test)]
mod tests;

impl Shell {
    /// The strip at the top of a session a workflow step waits on: "Workflow <name> - step
    /// <node> - [Continue] [Fail step]".
    pub(super) fn workflow_wait_banner(
        &self,
        id: i64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let workflows = self.workflows.clone()?;
        let WaitBanner {
            workflow,
            step,
            turn_running,
            ..
        } = workflows.read(cx).wait_banner(id)?;
        // Continue was pressed while the session's turn still runs: the step takes its outputs
        // when the turn ends, so neither button does anything until then.
        let label: SharedString = if turn_running {
            format!("Workflow {workflow} - step {step} - Waiting for the turn to end")
        } else {
            format!("Workflow {workflow} - step {step}")
        }
        .into();
        let answer = |choice: crate::workflows::WaitChoice| {
            cx.listener(move |this, _, _, cx| {
                this.workflow_answer_wait(id, choice, cx);
            })
        };
        Some(
            div()
                .id(("workflow-wait-banner", id as usize))
                .debug_selector(|| "workflow-wait-banner".into())
                .role(Role::Group)
                .aria_label(label.clone())
                .flex_shrink_0()
                .h(px(40.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(10.))
                .border_b_1()
                .border_color(content(0.1))
                .bg(content(0.05))
                .child(icon("zap", 14.).text_color(content(0.7)))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(content(0.85))
                        .child(label),
                )
                .child(
                    disabled(
                        primary_button(("workflow-wait-continue", id as usize), "Continue")
                            .debug_selector(|| "workflow-wait-continue".into()),
                        turn_running,
                    )
                    .when(!turn_running, |b| {
                        b.on_click(answer(crate::workflows::WaitChoice::Continue))
                    }),
                )
                .child(
                    disabled(
                        ghost_button(("workflow-wait-fail", id as usize), "Fail step")
                            .debug_selector(|| "workflow-wait-fail".into()),
                        turn_running,
                    )
                    .when(!turn_running, |b| {
                        b.on_click(answer(crate::workflows::WaitChoice::Fail))
                    }),
                )
                .into_any_element(),
        )
    }

    /// What the Workflows board draws for step session `id`: its chat (the shell's own
    /// conversation, as the Mono panel draws one). Nothing is copied.
    pub(crate) fn workflow_session_surface(
        &mut self,
        id: i64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let view = self.ensure_session(id, cx)?;
        view.update(cx, |v, cx| v.load(cx));
        Some(
            div()
                .id(("workflow-session-chat", id as usize))
                .debug_selector(|| "workflow-session-chat".into())
                .flex_1()
                .min_h_0()
                .child(view)
                .into_any_element(),
        )
    }

    /// The line over a step session's view: its agent, access and worktree.
    pub(crate) fn workflow_session_line(&self, id: i64, cx: &App) -> Option<String> {
        let summary = self.session_summaries.get(&id)?;
        let agent = Kind::parse(&summary.provider)
            .map_or_else(|| summary.provider.clone(), |kind| kind.label().to_owned());
        let mut parts = vec![agent];
        parts.push("Chat".to_owned());
        if let Some(view) = self.sessions.get(&id) {
            parts.push(view.read(cx).settings.access.label().to_owned());
        }
        if let Some(tree) = self.session_worktrees.get(&id).cloned().flatten() {
            let name = std::path::Path::new(&tree)
                .file_name()
                .map_or_else(|| tree.clone(), |n| n.to_string_lossy().into_owned());
            parts.push(format!("Worktree {name}"));
        }
        Some(parts.join(" \u{b7} "))
    }

    /// Shows step session `id` where it lives: the Workflows board in Runs mode on its run, with
    /// the card selected and the session open. False for a session no run started for a step.
    pub(crate) fn open_workflow_step(
        &mut self,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(step) = self.workflow_steps.get(&id).cloned() else {
            return false;
        };
        self.close_settings(window, cx);
        self.leave_app_search(cx);
        self.open_workflows(window, cx);
        if let Some(monos) = self.monos.clone() {
            monos.update(cx, |monos, cx| {
                monos.workflow_show_step(
                    &step.mark.workflow_id,
                    &step.mark.run_id,
                    &step.persisted,
                    id,
                    cx,
                )
            });
        }
        true
    }

    /// The user pressed a banner button. The step settles once; a press that finds nothing
    /// waiting (already answered, stopped) only redraws.
    pub(crate) fn workflow_answer_wait(
        &mut self,
        id: i64,
        choice: crate::workflows::WaitChoice,
        cx: &mut Context<Self>,
    ) {
        if let Some(workflows) = self.workflows.clone() {
            // The answer asks the shell whether the step's turn still runs, so it must not run
            // inside this update: it would lease the shell a second time. Deferred, it runs as
            // soon as the click's update ends.
            cx.defer(move |cx| {
                let _ = workflows.update(cx, |w, cx| w.answer_wait(id, choice, cx));
            });
        }
        cx.notify();
    }

    /// A step needs the user: the usual "needs you" notice, on this computer and the phone.
    pub(crate) fn workflow_needs_you(&mut self, id: i64, body: &str, cx: &mut Context<Self>) {
        if let Some(summary) = self.session_summaries.get(&id).cloned() {
            self.deliver_session_notice(
                &summary,
                "agentInput",
                body,
                Some(crate::sound::Cue::Input),
                cx,
            );
        }
        cx.notify();
    }

    /// A session's body: its chat, under the banner of a "Wait for me" step that waits on it.
    pub(super) fn session_body(
        &mut self,
        id: i64,
        chat: Option<Entity<Conversation>>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let body = self.chat_with_background(id, chat, cx);
        match self.workflow_wait_banner(id, cx) {
            Some(banner) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(banner)
                .child(body),
            None => body,
        }
    }
}
