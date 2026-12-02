//! The mark of a session that was started with a goal: a small icon in the sidebar row and a chip
//! in the open session's workspace bar. Its colour says how the goal stands, and hovering it shows
//! the condition and, when the goal is not met, why. No separate screen.
use crate::theme::*;
use gpui::{
    AnyElement, Context, ElementId, Hsla, IntoElement, Render, Role, SharedString, Window, div,
    prelude::*, px, rgb,
};
use monocode_core::goal::{Goal, Status};

/// The icon and colour of each status: sky while it runs, green when met, red when not met,
/// amber when Claude did not say.
pub(crate) fn look(status: Status) -> (&'static str, Hsla) {
    match status {
        Status::Running => ("circle-dot", rgb(0x7dd3fc).into()),
        Status::Met => ("check-circle-2", rgb(0x34d399).into()),
        Status::NotMet => ("circle-x", rgb(0xf87171).into()),
        Status::Unconfirmed => ("circle-alert", rgb(0xffb900).into()),
    }
}

/// What hovering the mark shows: the status with its reason, then the condition and the limit.
pub(crate) fn tooltip(goal: &Goal) -> String {
    let reason = goal
        .reason
        .as_deref()
        .map(|r| format!(": {r}"))
        .unwrap_or_default();
    let turns = if goal.status == Status::Running {
        format!("up to {} turns", goal.max_turns)
    } else {
        format!("{} of {} turns", goal.turns, goal.max_turns)
    };
    format!(
        "{}{reason}\n{}\n({turns})",
        goal.status.label(),
        goal.condition
    )
}

/// The icon alone, for a sidebar row.
pub(crate) fn mark(id: impl Into<ElementId>, goal: &Goal, side: f32) -> AnyElement {
    let (glyph, color) = look(goal.status);
    let text = tooltip(goal);
    div()
        .id(id)
        .role(Role::Image)
        .aria_label(text.replace('\n', " "))
        .size(px(16.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(icon(glyph, side).text_color(color))
        .tooltip(move |_, cx| cx.new(|_| GoalTooltip(text.clone().into())).into())
        .into_any_element()
}

/// The icon and its words, for the workspace bar.
pub(crate) fn chip(goal: &Goal) -> AnyElement {
    let (glyph, color) = look(goal.status);
    let text = tooltip(goal);
    div()
        .id("session-goal")
        .debug_selector(|| "session-goal".into())
        .role(Role::Group)
        .aria_label(text.replace('\n', " "))
        .flex_shrink_0()
        .h(px(24.))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .text_color(color)
        .child(icon(glyph, 14.).text_color(color))
        .child(goal.status.label())
        .tooltip(move |_, cx| cx.new(|_| GoalTooltip(text.clone().into())).into())
        .into_any_element()
}

struct GoalTooltip(SharedString);
impl Render for GoalTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(360.))
            .px_2()
            .py_1()
            .rounded_md()
            .bg(pane_fill())
            .border_1()
            .border_color(content(0.15))
            .text_size(px(12.))
            .text_color(content(1.))
            .child(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_has_its_own_icon_and_the_tooltip_names_the_goal_and_the_reason() {
        let looks: Vec<_> = [
            Status::Running,
            Status::Met,
            Status::NotMet,
            Status::Unconfirmed,
        ]
        .map(|s| look(s).0)
        .into();
        for (i, a) in looks.iter().enumerate() {
            assert!(looks.iter().skip(i + 1).all(|b| a != b), "{looks:?}");
        }
        let goal = Goal {
            condition: "PR opened, CI green".into(),
            max_turns: 200,
            status: Status::NotMet,
            reason: Some("turn limit (200 turns)".into()),
            turns: 200,
        };
        let text = tooltip(&goal);
        assert!(
            text.contains("Goal not met: turn limit (200 turns)"),
            "{text}"
        );
        assert!(text.contains("PR opened, CI green") && text.contains("200 of 200 turns"));
    }
}
