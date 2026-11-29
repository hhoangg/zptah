//! The inspector's model, schedule, output and settings parts (`NodeInspector.tsx`).
use super::super::panels::OpenPicker;
use super::super::scheduler::{habit_field, habit_icon_button};
use super::super::*;
use super::Pick;
use super::board::{BoardField, BoardPick};
use super::page::{basename, value_text};
use super::view::{FIELD_NOTE_INDENT, field_note, property, section, select_trigger};
use crate::pickers::{ModelList, ModelPicked, cached_model_name};
use crate::popover::Align;
use gpui::{Div, Stateful};
use monocode_core::mono::workflows::{
    board_edit::*,
    model::{
        DecisionModel, InputType, InputValue, Node, NodeKind, OutputField, OutputFieldType,
        SessionMode, TargetInstance, Workflow, WorkflowInput,
    },
    models::{
        DEFAULT_ACCOUNT, account_unavailable, literal_project, model_efforts, session_node_problem,
        stored_model_id,
    },
    output::session_builtins,
    report::field_in_report,
    validate::terminal_problems,
};
use monocode_core::provider::Kind;
use monocode_core::store::native_model;

use super::inspector::*;

impl Monos {
    // ---- how a session step runs ------------------------------------------------------------------

    /// The `surface` (chat or terminal) and `mode` (auto or wait for me) of a session step, and
    /// the built-in outputs it gets. Terminal is dimmed, with the reason under the control, when
    /// the step cannot run in the provider's own CLI.
    pub(super) fn board_session_how(
        &mut self,
        w: &Workflow,
        node: &Node,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = node.id.clone();
        let NodeKind::Session {
            harness,
            model,
            target,
            ..
        } = &node.kind
        else {
            return div();
        };
        let surface = node.kind.session_surface();
        let mode = node.kind.session_mode();
        let cloud = target.is_some();
        let project = project_path(w, node);
        let mut problems = terminal_problems(
            project.as_deref(),
            harness.as_deref(),
            model.as_deref(),
            cloud,
            cfg!(windows),
        );
        // The harness the model rows show counts too: a step that names none runs on it.
        let shown = self.board_model_state(node, cx).kind;
        if harness.as_deref().is_none_or(str::is_empty)
            && model.as_deref().is_none_or(str::is_empty)
            && shown != Kind::Claude
        {
            problems.push(format!(
                "A terminal step runs Claude only, but this step uses {}",
                shown.label()
            ));
        }
        let reason = problems.into_iter().next();
        let blocked: &[&str] = if reason.is_some() { &["terminal"] } else { &[] };
        let surface_id = id.clone();
        let surface_control = crate::segmented::segmented_with(
            "segmented",
            "wf-surface",
            "How the step runs",
            if surface.is_terminal() {
                "terminal"
            } else {
                "chat"
            },
            &[("chat", "Chat"), ("terminal", "Terminal")],
            blocked,
            cx,
            move |this: &mut Self, picked, cx| {
                this.board_node_edit(
                    &surface_id,
                    |n| {
                        if let NodeKind::Session { surface, .. } = &mut n.kind {
                            *surface = (picked == "terminal").then(|| "terminal".to_string());
                        }
                    },
                    cx,
                )
            },
        );
        let mode_id = id.clone();
        let mode_control = crate::segmented::segmented(
            "segmented",
            "wf-mode-of-step",
            "When the step ends",
            if mode == SessionMode::WaitForMe {
                "waitForMe"
            } else {
                "auto"
            },
            &[("auto", "Auto"), ("waitForMe", "Wait for me")],
            cx,
            move |this: &mut Self, picked, cx| {
                this.board_node_edit(
                    &mode_id,
                    |n| {
                        if let NodeKind::Session { mode, .. } = &mut n.kind {
                            *mode = (picked == "waitForMe").then(|| "waitForMe".to_string());
                        }
                    },
                    cx,
                )
            },
        );
        let builtins = session_builtins(surface, cloud).join(", ");
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_4()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(property("Opens as", surface_control))
                    .when_some(reason, |d, reason| {
                        d.child(
                            field_note(format!("Terminal is not available: {reason}"))
                                .pl(px(FIELD_NOTE_INDENT))
                                .id("wf-surface-reason")
                                .debug_selector(|| "wf-surface-reason".into())
                                .text_color(content(0.45)),
                        )
                    })
                    .child(property("Ends", mode_control))
                    .child(
                        field_note(if mode == SessionMode::WaitForMe {
                            "After the first turn you chat on in the session, then press Continue or Fail step."
                        } else {
                            "The step ends when the first turn ends."
                        })
                        .pl(px(FIELD_NOTE_INDENT))
                        .text_color(content(0.35)),
                    ),
            )
            .child(
                div()
                    .id("wf-builtin-outputs")
                    .debug_selector(|| "wf-builtin-outputs".into())
                    .px_4()
                    .pt_2()
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(content(0.35))
                    .child(format!("Built-in outputs: {builtins}")),
            )
    }

    // ---- the account ----------------------------------------------------------------------------

    /// The id of the account a local step that names none runs `kind` with: the one its project
    /// has selected (what the session composer uses), or the CLI login when the project is not
    /// known before the run.
    fn board_project_account(&self, node: &Node, kind: Kind, cx: &App) -> String {
        let project = literal_project(step_project(node)).map(|named| {
            // A folder name is the project the run resolves it to.
            monocode_core::mono::resolve_project(&self.wf.scope.projects, named)
                .unwrap_or_else(|_| named.to_string())
        });
        match (project, crate::accounts::get(cx)) {
            (Some(project), Some(center)) => center.read(cx).book.selected(kind, &project),
            _ => monocode_core::accounts::DEFAULT.to_string(),
        }
    }

    /// The accounts of `kind` the app has, as the session composer and the Monos list them: the
    /// first choice (empty value) is what a step that names none runs with, "Project default
    /// (label)" when the project selected a named account, else "Default"; then the CLI login
    /// when that is not it, then the named accounts by id. A cloud step lists only the accounts
    /// that carry a setup token or API key, as a cloud instance takes no other.
    pub(super) fn board_account_choices(
        &self,
        node: &Node,
        kind: Kind,
        cloud: bool,
        cx: &App,
    ) -> Vec<(String, String)> {
        let project_default = if cloud {
            monocode_core::accounts::DEFAULT.to_string()
        } else {
            self.board_project_account(node, kind, cx)
        };
        let mut rows = vec![(String::new(), "Default".to_string())];
        // A project that is an input is only known at run time.
        if !cloud && literal_project(step_project(node)).is_none() {
            rows[0].1 = "Project's account (chosen at run time)".to_string();
        }
        if let Some(center) = crate::accounts::get(cx) {
            let center = center.read(cx);
            let listed = center.book.list(kind);
            if project_default != monocode_core::accounts::DEFAULT {
                let label = listed
                    .iter()
                    .find(|a| a.id == project_default)
                    .map_or("Unknown account", |a| a.label.as_str());
                rows[0].1 = format!("Project default ({label})");
                let cli = listed
                    .iter()
                    .find(|a| a.is_default())
                    .map_or("CLI login", |a| a.label.as_str());
                rows.push((
                    monocode_core::accounts::DEFAULT.to_string(),
                    cli.to_string(),
                ));
            }
            rows.extend(
                listed
                    .into_iter()
                    .filter(|a| !a.is_default())
                    .filter(|a| !cloud || center.uses_claude_token(&a.id))
                    .map(|a| (a.id, a.label)),
            );
        }
        rows
    }

    /// The profile a step runs `kind` with: its named account when `kind` has it, else (a local
    /// step) the project's selected account, else the default account. The model list and the
    /// catalog are read for it, as `session_node_problem` and the runner do.
    pub(super) fn board_step_profile(
        &self,
        node: &Node,
        kind: Kind,
        cx: &App,
    ) -> monocode_core::accounts::Profile {
        let selector = step_account(node).map(str::trim).filter(|a| !a.is_empty());
        let Some(center) = crate::accounts::get(cx) else {
            return Default::default();
        };
        let Some(selector) = selector else {
            let cloud = matches!(
                &node.kind,
                NodeKind::Session {
                    target: Some(_),
                    ..
                }
            );
            if cloud {
                return Default::default();
            }
            let id = self.board_project_account(node, kind, cx);
            return center.read(cx).profile(&id);
        };
        let center = center.read(cx);
        match monocode_core::accounts::resolve(&center.book, kind, selector) {
            Ok(id) => center.profile(&id),
            // Moving the step to a harness that lacks the account drops it, so it runs with the
            // project's account there (see `board_model_picked`).
            Err(_)
                if !matches!(
                    &node.kind,
                    NodeKind::Session {
                        target: Some(_),
                        ..
                    }
                ) =>
            {
                center.profile(&self.board_project_account(node, kind, cx))
            }
            Err(_) => Default::default(),
        }
    }

    /// The profile of each harness for the step's model list.
    fn board_step_profiles(
        &self,
        node: &Node,
        cx: &App,
    ) -> std::collections::HashMap<Kind, monocode_core::accounts::Profile> {
        Kind::ALL
            .into_iter()
            .map(|kind| (kind, self.board_step_profile(node, kind, cx)))
            .collect()
    }

    /// The Account row of a session step: a select of "Default" and the accounts its harness
    /// has. A step that goes on in another step's instance keeps that instance's account, so it
    /// shows a note instead. An account the harness no longer has stays listed, flagged.
    pub(super) fn board_account_row(
        &mut self,
        node: &Node,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let NodeKind::Session { target, .. } = &node.kind else {
            return None;
        };
        if target
            .as_ref()
            .is_some_and(|t| !matches!(t.instance, TargetInstance::New))
        {
            return Some(
                property("Account", "The instance's own")
                    .id("wf-account")
                    .debug_selector(|| "wf-account".to_string())
                    .into_any_element(),
            );
        }
        let kind = self.board_model_state(node, cx).kind;
        let mut options = self.board_account_choices(node, kind, target.is_some(), cx);
        let project_default = if target.is_some() {
            monocode_core::accounts::DEFAULT.to_string()
        } else {
            self.board_project_account(node, kind, cx)
        };
        let named = step_account(node).map(str::trim).filter(|a| !a.is_empty());
        // The value the select holds: the id of the account the step names, as the list has it.
        let current = match (named, crate::accounts::get(cx)) {
            (None, _) => String::new(),
            // The CLI login is the first choice itself when the project default is it.
            (Some(_), _)
                if step_account(node).map(str::trim) == Some(monocode_core::accounts::DEFAULT)
                    && project_default == monocode_core::accounts::DEFAULT =>
            {
                String::new()
            }
            (Some(_), _)
                if step_account(node).map(str::trim) == Some(monocode_core::accounts::DEFAULT) =>
            {
                monocode_core::accounts::DEFAULT.to_string()
            }
            (Some(selector), center) => center
                .and_then(|c| {
                    monocode_core::accounts::resolve(&c.read(cx).book, kind, selector).ok()
                })
                .unwrap_or_else(|| selector.to_string()),
        };
        if !options.iter().any(|(value, _)| *value == current) {
            options.push((current.clone(), format!("{current} (not available)")));
        }
        let selected = Self::label_of(&options, &current);
        let problem = self.wf.board.as_ref().and_then(|b| {
            session_node_problem(node, &b.catalog)
                .filter(|p| *p == account_unavailable(&step_key(node)))
        });
        let id = node.id.clone();
        let field = self.workflow_field(
            format!("wf-pick:{:?}", BoardPick::Account(id.clone())),
            "Account".to_string(),
            selected,
            options,
            current,
            Pick::Board(BoardPick::Account(id)),
            cx,
        );
        let mut column = div().flex().flex_col().child(field);
        if let Some(problem) = problem {
            column = column.child(field_note(problem).debug_selector(|| "wf-account-issue".into()));
        }
        Some(
            property("Account", column)
                .id("wf-account")
                .debug_selector(|| "wf-account".to_string())
                .into_any_element(),
        )
    }

    // ---- the model ------------------------------------------------------------------------------

    pub(super) fn board_model_rows(
        &mut self,
        node: &Node,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let state = self.board_model_state(node, cx);
        let Some(b) = self.wf.board.as_ref() else {
            return Vec::new();
        };
        // An account that is gone is shown under the account row, not under the model.
        let problem = session_node_problem(node, &b.catalog)
            .filter(|p| *p != account_unavailable(&step_key(node)));
        let efforts = state
            .stored
            .as_deref()
            .and_then(|stored| model_efforts(&b.catalog, state.kind.id(), &step_key(node), stored))
            .unwrap_or_default();
        let anchor = b.model_anchor.clone();
        let label = cached_model_name(state.kind, state.native.as_deref());
        let id = node.id.clone();
        let picker = select_trigger(
            "wf-model",
            label.clone(),
            Some(provider_icon(state.kind.id(), 14.).into_any_element()),
            &anchor,
            true,
        )
        .debug_selector(|| "wf-model".into())
        .role(Role::Button)
        .aria_label(format!("Model: {label}"))
        .cursor_pointer()
        .on_click(cx.listener({
            let id = id.clone();
            move |this, _, window, cx| this.board_open_model_picker(&id, window, cx)
        }));
        let reset_id = id.clone();
        let under = if state.unset {
            field_note("App default").into_any_element()
        } else {
            field_note("Use app default")
                .id("wf-model-default")
                .debug_selector(|| "wf-model-default".into())
                .role(Role::Button)
                .aria_label("Use app default")
                .cursor_pointer()
                .self_start()
                .rounded_sm()
                .text_color(content(0.55))
                .hover(|s| s.bg(content(0.08)).text_color(content(1.)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.board_node_edit(
                        &reset_id,
                        |n| {
                            if let NodeKind::Session {
                                harness,
                                model,
                                effort,
                                account,
                                target,
                                ..
                            } = &mut n.kind
                            {
                                *harness = None;
                                *model = None;
                                *effort = None;
                                // An account belongs to the harness it was chosen for.
                                if target.is_none() {
                                    *account = None;
                                }
                            }
                        },
                        cx,
                    )
                }))
                .into_any_element()
        };
        // The note and the error sit in the field's column, under the field.
        let mut column = div().flex().flex_col().child(picker).child(under);
        if let Some(problem) = problem {
            column = column.child(field_note(problem).debug_selector(|| "wf-model-issue".into()));
        }
        let mut out = vec![property("Model", column).into_any_element()];
        if !efforts.is_empty() {
            let current = match &node.kind {
                NodeKind::Session { effort, .. } => effort.clone().unwrap_or_default(),
                _ => String::new(),
            };
            let options: Vec<(String, String)> = efforts
                .iter()
                .map(|e| (e.clone(), effort_name(e)))
                .collect();
            let selected = if current.is_empty() {
                "Default".to_string()
            } else {
                effort_name(&current)
            };
            out.push(
                self.pick_row(
                    "Effort",
                    BoardPick::Effort(id),
                    &selected,
                    options,
                    &current,
                    cx,
                )
                .into_any_element(),
            );
        }
        out
    }

    /// The model picker answered: the node names its harness and model, as the file stores them.
    /// A new model has its own effort levels, so the old choice does not carry over.
    pub(super) fn board_model_picked(
        &mut self,
        node: &str,
        kind: monocode_core::provider::Kind,
        native: Option<String>,
        cx: &mut Context<Self>,
    ) {
        // The account stays only when the new harness has it: ids are per harness, and a label
        // may exist for one harness and not the other.
        let keeps_account = self
            .wf
            .board
            .as_ref()
            .and_then(|b| b.node(node))
            .and_then(|n| step_account(n).map(str::to_owned))
            .is_none_or(|selector| {
                crate::accounts::get(cx).is_some_and(|center| {
                    monocode_core::accounts::resolve(&center.read(cx).book, kind, &selector).is_ok()
                })
            });
        self.board_node_edit(
            node,
            |n| {
                if let NodeKind::Session {
                    harness,
                    model,
                    effort,
                    account,
                    ..
                } = &mut n.kind
                {
                    *harness = Some(kind.id().to_string());
                    *model = stored_model_id(kind, native.as_deref());
                    *effort = None;
                    if !keeps_account {
                        *account = None;
                    }
                }
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn board_open_model_picker(
        &mut self,
        node: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(step) = self.wf.board.as_ref().and_then(|b| b.node(node).cloned()) else {
            return;
        };
        let state = self.board_model_state(&step, cx);
        let profiles = self.board_step_profiles(&step, cx);
        let id = node.to_string();
        let anchor = self
            .wf
            .board
            .as_ref()
            .map(|b| b.model_anchor.clone())
            .unwrap_or_default();
        self.open_model_list(
            state.kind,
            state.native,
            profiles,
            anchor,
            move |this, kind, native, cx| this.board_model_picked(&id, kind, native, cx),
            window,
            cx,
        );
    }

    /// The model list as a flyout under `anchor`; `picked` hears the harness and model chosen.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_model_list(
        &mut self,
        kind: monocode_core::provider::Kind,
        native: Option<String>,
        profiles: std::collections::HashMap<Kind, monocode_core::accounts::Profile>,
        anchor: AnchorSlot,
        picked: impl Fn(&mut Self, monocode_core::provider::Kind, Option<String>, &mut Context<Self>)
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self.wf.scope.project.clone();
        let list = cx.new(|cx| ModelList::new_for_workflow(kind, native, &project, profiles, cx));
        let focus = list.read(cx).search_focus(cx);
        let chosen = cx.subscribe(&list, move |this, _, event: &ModelPicked, cx| {
            this.picker = None;
            picked(this, event.0, event.1.clone(), cx);
        });
        let menu = cx.new(|cx| {
            Menu::new(
                "Model",
                vec![crate::popover::MenuItem::Custom(list.into(), focus)],
                window,
                cx,
            )
            .width(400.)
        });
        let closed = cx.subscribe(&menu, |this, _, _: &MenuEvent, cx| {
            this.picker = None;
            cx.notify();
        });
        self.picker = Some(OpenPicker {
            menu,
            anchor: Anchor::Slot(anchor),
            width: 400.,
            align: Align::Start,
            _events: vec![chosen, closed],
        });
        cx.notify();
    }

    // ---- schedule, outputs ----------------------------------------------------------------------

    pub(super) fn board_schedule(
        &mut self,
        id: &str,
        schedule: &monocode_core::mono::habits::Schedule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = schedule.schedule_kind.clone();
        let pick = |this: &mut Self,
                    label: &'static str,
                    pick: BoardPick,
                    options: Vec<(String, String)>,
                    current: String,
                    cx: &mut Context<Self>| {
            let selected = Self::label_of(&options, &current);
            this.workflow_picker(
                format!("wf-pick:{pick:?}"),
                label.to_string(),
                selected,
                options,
                current,
                Pick::Board(pick),
                cx,
            )
        };
        let days = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ];
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .py_0p5()
            .child(pick(
                self,
                "Repeats",
                BoardPick::ScheduleKind(id.to_string()),
                choices(&[
                    ("daily", "Daily"),
                    ("weekdays", "Weekdays"),
                    ("weekly", "Weekly"),
                    ("hourly", "Hourly"),
                    ("interval", "Every N hours"),
                ]),
                kind.clone(),
                cx,
            ));
        if kind == "interval" {
            let options = (1..=24)
                .map(|h| {
                    (
                        h.to_string(),
                        format!("{h} hour{}", if h == 1 { "" } else { "s" }),
                    )
                })
                .collect();
            row = row.child(pick(
                self,
                "Hours between runs",
                BoardPick::ScheduleHours(id.to_string()),
                options,
                schedule.interval_hours.unwrap_or(24).to_string(),
                cx,
            ));
        }
        if kind == "weekly" {
            row = row
                .child(div().text_color(content(0.45)).child("on"))
                .child(pick(
                    self,
                    "Day",
                    BoardPick::ScheduleDay(id.to_string()),
                    days.iter()
                        .enumerate()
                        .map(|(i, d)| (i.to_string(), d.to_string()))
                        .collect(),
                    schedule.day_of_week.to_string(),
                    cx,
                ));
        }
        row = row.child(
            div()
                .text_color(content(0.45))
                .child(if kind == "interval" { "from" } else { "at" }),
        );
        if kind == "hourly" {
            row = row.child(pick(
                self,
                "Minute",
                BoardPick::ScheduleMinute(id.to_string()),
                [0, 15, 30, 45]
                    .iter()
                    .map(|m| (m.to_string(), format!(":{m:02}")))
                    .collect(),
                schedule.minute.to_string(),
                cx,
            ));
        } else {
            let spec = BoardField::Time(id.to_string());
            let selector = spec.key();
            let field = self.board_field(
                spec,
                "Time",
                "09:00",
                &schedule.time,
                false,
                Some(5),
                window,
                cx,
            );
            row = row.child(
                habit_field(field)
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .w(px(84.))
                    .h(px(28.))
                    .bg(content(0.1)),
            );
        }
        row.into_any_element()
    }

    /// The cases of a Switch: a name each, a button to add one and one to remove each.
    pub(super) fn board_cases(
        &mut self,
        id: &str,
        cases: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let add_id = id.to_string();
        let add = Self::section_button("wf-case-add", "Add case", "plus")
            .on_click(cx.listener(move |this, _, _, cx| this.board_add_case(&add_id, cx)));
        let mut body = div().px_1().flex().flex_col().gap_1();
        for case in cases {
            let spec = BoardField::CaseName(id.to_string(), case.clone());
            let selector = spec.key();
            let input = self.board_field(spec, "Case", "", case, false, None, window, cx);
            let (remove_id, remove_case) = (id.to_string(), case.clone());
            let remove_selector = format!("wf-case-remove-{case}");
            let mut row = div().flex().items_center().gap_1p5().child(
                div().flex_1().min_w_0().child(
                    habit_field(input)
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector.clone())
                        .h(px(28.))
                        .bg(content(0.1)),
                ),
            );
            // A Switch needs a case, so the last one cannot be removed.
            if cases.len() > 1 {
                row = row.child(
                    habit_icon_button(
                        SharedString::from(remove_selector.clone()),
                        "Remove case",
                        "close",
                    )
                    .debug_selector(move || remove_selector.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.board_remove_case(&remove_id, &remove_case, cx)
                    })),
                );
            }
            body = body.child(row);
        }
        body = body.child(
            div()
                .px_1()
                .text_size(px(12.))
                .line_height(px(20.))
                .text_color(content(0.4))
                .child("Anything that matches no case leaves by default."),
        );
        section("Cases", Some(add.into_any_element())).child(body)
    }

    pub(super) fn board_outputs(
        &mut self,
        id: &str,
        fields: &monocode_core::mono::workflows::ordered::OrderedMap<OutputField>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let add_id = id.to_string();
        let add = Self::section_button("wf-output-add", "Add output field", "plus").on_click(
            cx.listener(move |this, _, _, cx| {
                this.board_node_edit(
                    &add_id,
                    |n| {
                        if let NodeKind::Session { output, .. } = &mut n.kind {
                            let name = next_field_name(output);
                            output.insert(name, OutputField::new(OutputFieldType::String));
                        }
                    },
                    cx,
                )
            }),
        );
        let mut body = div().px_1().flex().flex_col().gap_1();
        if fields.is_empty() {
            body = body.child(
                div()
                    .px_1()
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(content(0.4))
                    .child("Later steps can use what this session reports, as {{id.field}}."),
            );
        }
        for (name, field) in fields.iter() {
            let spec = BoardField::OutputName(id.to_string(), name.clone());
            let selector = spec.key();
            let input = self.board_field(spec, "Name", "", name, false, None, window, cx);
            let ty = OUTPUT_TYPES
                .iter()
                .find(|(v, _)| {
                    OutputFieldType::ALL
                        .iter()
                        .any(|(n, t)| n == v && *t == field.ty)
                })
                .map_or("string", |(v, _)| v);
            let options = choices(&OUTPUT_TYPES);
            let selected = Self::label_of(&options, ty);
            let picker = self.workflow_picker(
                format!("wf-pick:OutputType({id},{name})"),
                format!("Type of {name}"),
                selected,
                options,
                ty.to_string(),
                Pick::Board(BoardPick::OutputType(id.to_string(), name.clone())),
                cx,
            );
            let on = field_in_report(field);
            let (toggle_id, toggle_name) = (id.to_string(), name.clone());
            let (remove_id, remove_name) = (id.to_string(), name.clone());
            let toggle_selector = format!("wf-output-report-{name}");
            let remove_selector = format!("wf-output-remove-{name}");
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div().flex_1().min_w_0().child(
                            habit_field(input)
                                .id(SharedString::from(selector.clone()))
                                .debug_selector(move || selector.clone())
                                .h(px(28.))
                                .bg(content(0.1)),
                        ),
                    )
                    .child(picker)
                    .child(
                        div()
                            .id(SharedString::from(toggle_selector.clone()))
                            .debug_selector(move || toggle_selector.clone())
                            .role(Role::Button)
                            .aria_label("In report")
                            .aria_selected(on)
                            .cursor_pointer()
                            .h(px(28.))
                            .px_2()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .rounded_md()
                            .text_size(px(11.))
                            .when(on, |d| d.bg(content(0.15)).text_color(content(1.)))
                            .when(!on, |d| {
                                d.text_color(content(0.45)).hover(|s| s.bg(content(0.08)))
                            })
                            .child("In report")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.board_node_edit(
                                    &toggle_id,
                                    |n| {
                                        if let NodeKind::Session { output, .. } = &mut n.kind {
                                            *output = toggle_in_report(output, &toggle_name);
                                        }
                                    },
                                    cx,
                                )
                            })),
                    )
                    .child(
                        habit_icon_button(
                            SharedString::from(remove_selector.clone()),
                            "Remove output field",
                            "close",
                        )
                        .debug_selector(move || remove_selector.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.board_node_edit(
                                &remove_id,
                                |n| {
                                    if let NodeKind::Session { output, .. } = &mut n.kind {
                                        output.remove(&remove_name);
                                    }
                                },
                                cx,
                            )
                        })),
                    ),
            );
        }
        section("Output", Some(add.into_any_element())).child(body)
    }

    // ---- the settings -----------------------------------------------------------------------------

    /// The Settings mode: name, description, inputs, requirements, and how AI decisions and the
    /// run summary work.
    pub(super) fn board_settings(
        &mut self,
        scope: &Scope,
        w: &Workflow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name_field = self.board_field(
            BoardField::Name,
            "Workflow name",
            "Name",
            &w.name,
            false,
            Some(80),
            window,
            cx,
        );
        let name = section("Name", None).child(
            habit_field(name_field)
                .id("wf-board-name")
                .debug_selector(|| "wf-board-name".into())
                .h(px(28.))
                .bg(content(0.1)),
        );
        let description = self.long_text(
            "What it does",
            BoardField::Description,
            w.description.as_deref().unwrap_or(""),
            "A line on what this workflow is for.",
            window,
            cx,
        );
        let problem = self.wf.board.as_ref().and_then(|b| b.input_problem.clone());
        let mut rows = div().px_2().flex().flex_col().gap_0p5();
        for (name, input) in w.inputs.iter() {
            let field = self.board_input_value(scope, w, name, input, window, cx);
            let remove = name.clone();
            let selector = format!("wf-input-remove-{name}");
            rows = rows.child(property(
                name.clone(),
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(field))
                    .child(
                        habit_icon_button(
                            SharedString::from(selector.clone()),
                            "Remove input",
                            "close",
                        )
                        .debug_selector(move || selector.clone())
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.board_remove_input(&remove, cx)),
                        ),
                    ),
            ));
        }
        let mut inputs = section("Inputs", None);
        if w.inputs.is_empty() {
            inputs = inputs.child(
                div()
                    .px_2()
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(content(0.4))
                    .child(
                        "Values the steps use as {{inputs.name}}. A project you pick for a step is added here.",
                    ),
            );
        } else {
            inputs = inputs.child(rows);
        }
        if let Some(problem) = problem {
            inputs = inputs.child(
                div()
                    .debug_selector(|| "wf-input-problem".into())
                    .px_2()
                    .text_size(px(12.))
                    .text_color(gpui::Hsla::from(rgb(RED)).opacity(0.8))
                    .child(problem),
            );
        }
        inputs = inputs.child(self.board_add_input_row(w, window, cx));
        let workspace = self.board_workspace_section(scope, w, window, cx);
        let requires = self.board_requires_section(w, window, cx);
        let decisions = self.board_decisions_section(w, cx);
        let summary = self.board_summary_section(w, window, cx);
        div()
            .flex()
            .flex_col()
            .child(name)
            .child(description)
            .child(inputs)
            .child(workspace)
            .child(requires)
            .child(decisions)
            .child(summary)
            .into_any_element()
    }

    /// Where a run works and how many go at once: whether each run gets a worktree of its own,
    /// of which project (an app project, or a project input) and from which branch, and the
    /// number of runs at the same time (1 to 10). D51: edited here, not on the board.
    fn board_workspace_section(
        &mut self,
        scope: &Scope,
        w: &Workflow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        use monocode_core::mono::workflows::model::{CONCURRENCY_LIMIT, WorkspaceMode};
        let mode = match w.workspace.mode {
            WorkspaceMode::PerRun => "perRun",
            WorkspaceMode::None => "none",
        };
        let mode_row = self.choice_row(
            "Each run works",
            BoardPick::WorkspaceMode,
            vec![
                ("perRun".into(), "In its own worktree".into()),
                ("none".into(), "In the project folder".into()),
            ],
            mode,
            cx,
        );
        // An app project by path, or one of the workflow's project inputs.
        let current = w.workspace.project.clone();
        let mut options: Vec<(String, String)> = vec![(String::new(), "None".into())];
        options.extend(scope.projects.iter().map(|p| (p.clone(), basename(p))));
        options.extend(
            w.inputs
                .iter()
                .filter(|(_, input)| input.ty == InputType::Project)
                .map(|(name, _)| (format!("{{{{inputs.{name}}}}}"), format!("Input {name}"))),
        );
        if !current.is_empty() && !options.iter().any(|(value, _)| *value == current) {
            options.push((current.clone(), basename(&current)));
        }
        let project_row = self.choice_row(
            "Project",
            BoardPick::WorkspaceProject,
            options,
            &current,
            cx,
        );
        let per_run = w.workspace.mode == WorkspaceMode::PerRun;
        let branch = w.workspace.base_branch.clone().unwrap_or_default();
        let branch_row = per_run.then(|| {
            self.text_row(
                "Base branch",
                BoardField::BaseBranch,
                &branch,
                "main",
                window,
                cx,
            )
        });
        let limit = w.concurrency.limit();
        let limits: Vec<(String, String)> = (1..=CONCURRENCY_LIMIT)
            .map(|n| (n.to_string(), n.to_string()))
            .collect();
        let concurrency_row = self.choice_row(
            "Runs at the same time",
            BoardPick::Concurrency,
            limits,
            &limit.to_string(),
            cx,
        );
        section("Workspace", None)
            .id("wf-workspace")
            .debug_selector(|| "wf-workspace".into())
            .child(
                div()
                    .px_2()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .pb_1()
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .text_color(content(0.35))
                            .child(
                                "A run in its own worktree starts from the base branch of the project, and its branch and worktree stay after the run until you remove them. Runs that wait for a free slot start in the order they were asked.",
                            ),
                    )
                    .child(mode_row)
                    .child(project_row)
                    .children(branch_row)
                    .child(concurrency_row),
            )
    }

    /// The model that answers the workflow's AI decisions (an If, a Switch or a loop the AI
    /// decides). Without one the decision uses the model of the step before it.
    fn board_decisions_section(&mut self, w: &Workflow, cx: &mut Context<Self>) -> Stateful<Div> {
        let mono_kind = self.board_mono_kind(cx);
        let Some(b) = self.wf.board.as_ref() else {
            return section("AI decisions", None).id("wf-decisions");
        };
        let anchor = b.decision_anchor.clone();
        let model = w.decision_model.clone();
        let kind = model
            .as_ref()
            .and_then(|m| Kind::parse(&m.harness))
            .or(mono_kind)
            .unwrap_or(Kind::Claude);
        let native = model
            .as_ref()
            .and_then(|m| native_model(m.model.as_deref()?, kind.id()));
        let efforts = model
            .as_ref()
            .and_then(|m| {
                model_efforts(&b.catalog, kind.id(), DEFAULT_ACCOUNT, m.model.as_deref()?)
            })
            .unwrap_or_default();
        let label = match &model {
            Some(_) => cached_model_name(kind, native.as_deref()),
            None => "The model of the step before it".into(),
        };
        let leading = model
            .is_some()
            .then(|| provider_icon(kind.id(), 14.).into_any_element());
        let picker = select_trigger("wf-decision-model", label.clone(), leading, &anchor, true)
            .debug_selector(|| "wf-decision-model".into())
            .role(Role::Button)
            .aria_label(format!("Decision model: {label}"))
            .cursor_pointer()
            .on_click(
                cx.listener(move |this, _, window, cx| this.board_open_decision_picker(window, cx)),
            );
        let under = if model.is_none() {
            field_note("Used when an AI decides").into_any_element()
        } else {
            field_note("Use the model of the step before it")
                .id("wf-decision-default")
                .debug_selector(|| "wf-decision-default".into())
                .role(Role::Button)
                .aria_label("Use the model of the step before it")
                .cursor_pointer()
                .self_start()
                .rounded_sm()
                .text_color(content(0.55))
                .hover(|s| s.bg(content(0.08)).text_color(content(1.)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.board_meta_edit(|m| m.decision_model = None, cx)
                }))
                .into_any_element()
        };
        let mut block = section("AI decisions", None)
            .id("wf-decisions")
            .debug_selector(|| "wf-decisions".into())
            .child(div().px_2().flex().flex_col().gap_0p5().child(property(
                "Model",
                div().flex().flex_col().child(picker).child(under),
            )));
        if let Some(model) = &model
            && !efforts.is_empty()
        {
            let current = model.effort.clone().unwrap_or_default();
            let options: Vec<(String, String)> = efforts
                .iter()
                .map(|e| (e.clone(), effort_name(e)))
                .collect();
            let selected = if current.is_empty() {
                "Default".to_string()
            } else {
                effort_name(&current)
            };
            block = block.child(div().px_2().child(self.pick_row(
                "Effort",
                BoardPick::DecisionEffort,
                &selected,
                options,
                &current,
                cx,
            )));
        }
        block
    }

    /// The decision model picker answered: the workflow names its harness and model, as the file
    /// stores them. A new model has its own effort levels, so the old choice does not carry over.
    pub(super) fn board_decision_picked(
        &mut self,
        kind: Kind,
        native: Option<String>,
        cx: &mut Context<Self>,
    ) {
        // A harness's own default has no id to store: the file keeps only the harness, and the
        // run asks that harness's default model.
        let model = stored_model_id(kind, native.as_deref());
        self.board_meta_edit(
            |m| {
                m.decision_model = Some(DecisionModel {
                    harness: kind.id().to_string(),
                    model,
                    effort: None,
                })
            },
            cx,
        );
    }

    fn board_open_decision_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.wf.board.as_ref() else {
            return;
        };
        let anchor = b.decision_anchor.clone();
        let model = b.meta.decision_model.clone();
        let kind = model
            .as_ref()
            .and_then(|m| Kind::parse(&m.harness))
            .or(self.board_mono_kind(cx))
            .unwrap_or(Kind::Claude);
        let native = model
            .as_ref()
            .and_then(|m| native_model(m.model.as_deref()?, kind.id()));
        self.open_model_list(
            kind,
            native,
            // The decision model runs on the default account.
            Default::default(),
            anchor,
            |this, kind, native, cx| this.board_decision_picked(kind, native, cx),
            window,
            cx,
        );
    }

    /// Who is told when a run ends, and what the summary says: the Mono it is sent to besides
    /// the run page, and a template for its text.
    fn board_summary_section(
        &mut self,
        w: &Workflow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let current = w
            .report_to
            .as_ref()
            .and_then(|r| r.mono.clone())
            .unwrap_or_default();
        let mut options: Vec<(String, String)> = vec![(String::new(), "No one".into())];
        options.extend(
            self.roster
                .monos
                .iter()
                .map(|mono| (mono.id.clone(), mono.label())),
        );
        // A Mono that is gone stays choosable, so the value is not hidden.
        if !current.is_empty() && !options.iter().any(|(id, _)| *id == current) {
            options.push((current.clone(), current.clone()));
        }
        let report = self.choice_row("Send to", BoardPick::ReportTo, options, &current, cx);
        let template = self.long_text(
            "Summary template",
            BoardField::SummaryTemplate,
            w.summary_template.as_deref().unwrap_or(""),
            "Leave empty for the usual summary. Use {{run.status}}, {{run.name}} and {{<step>.<field>}}.",
            window,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .child(
                section("Run summary", None)
                    .id("wf-summary")
                    .debug_selector(|| "wf-summary".into())
                    .child(
                        div()
                            .px_2()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .pb_1()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(content(0.35))
                                    .child(
                                        "Every run ends with a summary on its page and in a notification. It also goes to the Mono that started the run.",
                                    ),
                            )
                            .child(report),
                    ),
            )
            .child(template)
    }

    /// What the workflow needs on a machine before it can run: commands, environment variables and
    /// MCP servers, each by name. Declared, never run.
    pub(super) fn board_requires_section(
        &mut self,
        w: &Workflow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let problems: Vec<String> = self
            .wf
            .board
            .as_ref()
            .map(|b| {
                b.issues
                    .iter()
                    .filter(|i| {
                        i.node_id.is_none() && i.message.to_lowercase().contains("requirement")
                    })
                    .map(|i| i.message.clone())
                    .collect()
            })
            .unwrap_or_default();
        let add = Self::section_button("wf-require-add", "Add requirement", "plus")
            .on_click(cx.listener(|this, _, _, cx| this.board_add_requirement(cx)))
            .into_any_element();
        let mut block = section("Requires", Some(add))
            .id("wf-requires")
            .debug_selector(|| "wf-requires".into());
        if w.requires.is_empty() {
            block = block.child(
                div()
                    .px_2()
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(content(0.4))
                    .child("Commands, environment variables and MCP servers this machine needs before it runs."),
            );
        }
        let kinds = choices(&[
            ("cli", "Command"),
            ("env", "Variable"),
            ("mcp", "MCP server"),
        ]);
        for (at, requirement) in w.requires.iter().enumerate() {
            let kind_key = requirement.kind.key();
            let picker = self.workflow_picker(
                format!("wf-require-kind-{at}"),
                "Requirement kind".into(),
                Self::label_of(&kinds, kind_key),
                kinds.clone(),
                kind_key.to_string(),
                Pick::Board(BoardPick::RequireKind(at)),
                cx,
            );
            let name = self.board_field(
                BoardField::RequireName(at),
                "Requirement name",
                "Name",
                &requirement.name,
                false,
                None,
                window,
                cx,
            );
            let hint_field = self.board_field(
                BoardField::RequireHint(at),
                "Requirement hint",
                "Hint, e.g. brew install gh",
                requirement.hint.as_deref().unwrap_or(""),
                false,
                None,
                window,
                cx,
            );
            let selector = format!("wf-require-remove-{at}");
            block = block.child(
                div()
                    .id(SharedString::from(format!("wf-require-{at}")))
                    .debug_selector(move || format!("wf-require-{at}"))
                    .px_2()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(picker)
                            .child(
                                div().flex_1().min_w_0().child(
                                    habit_field(name)
                                        .debug_selector(move || format!("wf-require-name-{at}"))
                                        .h(px(28.))
                                        .bg(content(0.1)),
                                ),
                            )
                            .child(
                                habit_icon_button(
                                    SharedString::from(selector.clone()),
                                    "Remove requirement",
                                    "close",
                                )
                                .debug_selector(move || selector.clone())
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.board_remove_requirement(at, cx),
                                )),
                            ),
                    )
                    .child(
                        habit_field(hint_field)
                            .debug_selector(move || format!("wf-require-hint-{at}"))
                            .h(px(28.))
                            .bg(content(0.1)),
                    ),
            );
        }
        for problem in problems.into_iter().take(1) {
            block = block.child(
                div()
                    .debug_selector(|| "wf-require-problem".into())
                    .px_2()
                    .text_size(px(12.))
                    .text_color(gpui::Hsla::from(rgb(RED)).opacity(0.8))
                    .child(problem),
            );
        }
        block
    }

    pub(super) fn board_input_value(
        &mut self,
        scope: &Scope,
        w: &Workflow,
        name: &str,
        input: &WorkflowInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let value = w.input_values.get(name);
        let pick = BoardPick::InputValue(name.to_string());
        match input.ty {
            InputType::Project => {
                let current = match value {
                    Some(InputValue::String(p)) => p.clone(),
                    _ => String::new(),
                };
                let mut options: Vec<(String, String)> = scope
                    .projects
                    .iter()
                    .map(|p| (p.clone(), basename(p)))
                    .collect();
                if !current.is_empty() && !options.iter().any(|(p, _)| *p == current) {
                    options.insert(0, (current.clone(), basename(&current)));
                }
                let selected = options
                    .iter()
                    .find(|(p, _)| *p == current)
                    .map_or_else(|| "Choose a project".to_string(), |(_, l)| l.clone());
                self.workflow_field(
                    format!("wf-pick:{pick:?}"),
                    name.to_string(),
                    selected,
                    options,
                    current,
                    Pick::Board(pick),
                    cx,
                )
            }
            InputType::Boolean => {
                let current = match value {
                    Some(InputValue::Bool(true)) => "on",
                    Some(InputValue::Bool(false)) => "off",
                    _ => "",
                };
                let selected = match current {
                    "on" => "On",
                    "off" => "Off",
                    _ => "Choose",
                };
                self.workflow_field(
                    format!("wf-pick:{pick:?}"),
                    name.to_string(),
                    selected.to_string(),
                    choices(&[("on", "On"), ("off", "Off")]),
                    current.to_string(),
                    Pick::Board(pick),
                    cx,
                )
            }
            InputType::String | InputType::Number => {
                let spec = BoardField::InputValue(name.to_string());
                let selector = spec.key();
                let placeholder = input
                    .description
                    .clone()
                    .unwrap_or_else(|| name.to_string());
                let field = self.board_field(
                    spec,
                    name,
                    &placeholder,
                    &value_text(value),
                    false,
                    None,
                    window,
                    cx,
                );
                habit_field(field)
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .h(px(28.))
                    .bg(content(0.1))
                    .into_any_element()
            }
        }
    }

    pub(super) fn board_add_input_row(
        &mut self,
        w: &Workflow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ty = self
            .wf
            .board
            .as_ref()
            .map(|b| b.new_input_type.clone())
            .unwrap_or_else(|| "string".into());
        let field = self.board_field(
            BoardField::NewInput,
            "New input name",
            "New input",
            "",
            false,
            None,
            window,
            cx,
        );
        let typed = field.read(cx).content.to_string();
        let problem = input_name_problem(&typed, &|n| w.inputs.contains_key(n));
        let ready = !typed.is_empty() && problem.is_none();
        let options = choices(&INPUT_TYPES);
        let selected = Self::label_of(&options, &ty);
        let picker = self.workflow_picker(
            "wf-pick:NewInputType".into(),
            "New input type".into(),
            selected,
            options,
            ty.clone(),
            Pick::Board(BoardPick::NewInputType),
            cx,
        );
        let add = Self::section_button("wf-input-add", "Add input", "plus")
            .when(!ready, |d| d.opacity(0.4))
            .on_click(cx.listener(move |this, _, _, cx| {
                if ready {
                    this.board_add_input(&typed, &ty, cx);
                    if let Some(f) = this.fields.get(&BoardField::NewInput.key()).cloned() {
                        f.update(cx, |f, cx| f.set_text(String::new(), cx));
                    }
                }
            }));
        div()
            .px_2()
            .pt_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div().flex_1().min_w_0().child(
                            habit_field(field)
                                .debug_selector(|| "wf-input-new".into())
                                .h(px(28.))
                                .bg(content(0.1)),
                        ),
                    )
                    .child(picker)
                    .child(add),
            )
            .children(problem.map(|p| {
                div()
                    .px_2()
                    .pt_1()
                    .text_size(px(11.))
                    .text_color(gpui::Hsla::from(rgb(RED)).opacity(0.8))
                    .child(p)
            }))
    }
}
