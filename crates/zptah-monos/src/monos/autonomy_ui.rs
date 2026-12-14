//! Settings > Autonomy of a Mono (`mono::autonomy`): its level, a level per class of app action,
//! the task categories the user names, and the hard rules that hold at every level. The PWA
//! changes the same setting through `mono.update` (lowering only), which lands in
//! [`Monos::set_autonomy`] too.
use super::panels::{button, card, chips, heading, setting};
use super::*;
use monocode_core::mono::autonomy::{self, Autonomy, Class, HARD_RULES, Level, TaskCategory};

/// The key of the new task category's name field.
const NEW_TASK_FIELD: &str = "autonomy-new-task";

/// The level chips: Observe, Propose, Act.
fn level_chips(
    id: &'static str,
    current: Level,
    cx: &mut Context<Monos>,
    pick: impl Fn(&mut Monos, Level, &mut Context<Monos>) + Clone + 'static,
) -> AnyElement {
    chips(
        id,
        current,
        [
            (Level::Observe, 0, "Observe"),
            (Level::Propose, 1, "Propose"),
            (Level::Act, 2, "Act"),
        ],
        cx,
        pick,
    )
}

impl Monos {
    /// Changes the autonomy of Mono `id`, saves it and hands it to its chat (the context names
    /// the levels) and to its running browser gate (the Browser class caps its trust level).
    pub fn set_autonomy(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut Autonomy),
        cx: &mut Context<Self>,
    ) {
        let Some(mono) = self.roster.get_mut(id) else {
            return;
        };
        change(&mut mono.autonomy);
        mono.autonomy.normalize();
        if let Some(browser) = &mono.browser {
            monocode_core::mono::browser::server::servers()
                .update_policy(id, browser.policy_for(&mono.autonomy));
        }
        self.save(cx);
        self.configure_chat(id, cx);
        cx.notify();
    }

    fn set_active_autonomy(&mut self, change: impl FnOnce(&mut Autonomy), cx: &mut Context<Self>) {
        if let Some(id) = self.active.clone() {
            self.set_autonomy(&id, change, cx);
        }
    }

    fn add_task_category(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get(NEW_TASK_FIELD).cloned() else {
            return;
        };
        let text = field.read(cx).content.to_string();
        let Ok(name) = autonomy::clean_task_name(&text) else {
            return;
        };
        let full = self
            .active
            .as_ref()
            .and_then(|id| self.roster.get(id))
            .is_some_and(|m| m.autonomy.tasks.len() >= autonomy::MAX_TASKS);
        if full {
            return;
        }
        self.set_active_autonomy(
            |a| {
                if a.task(&name).is_none() {
                    // A new category starts at Propose: it can only lower a class, so it never
                    // grants more than the class already has.
                    a.tasks.push(TaskCategory {
                        name,
                        level: Level::Propose,
                    });
                }
            },
            cx,
        );
        field.update(cx, |f, cx| f.set_text(String::new(), cx));
    }

    pub(super) fn autonomy_page(&mut self, mono: &Mono, cx: &mut Context<Self>) -> AnyElement {
        let current = mono.autonomy.clone();
        let mut classes = card();
        for (index, class) in Class::ALL.into_iter().enumerate() {
            let own = current.classes.get(&class).copied();
            let control = chips(
                class_id(class),
                own,
                [
                    (None, 0, "Default"),
                    (Some(Level::Observe), 1, "Observe"),
                    (Some(Level::Propose), 2, "Propose"),
                    (Some(Level::Act), 3, "Act"),
                ],
                cx,
                move |this, choice, cx| {
                    this.set_active_autonomy(
                        |a| match choice {
                            Some(level) => {
                                a.classes.insert(class, level);
                            }
                            None => {
                                a.classes.remove(&class);
                            }
                        },
                        cx,
                    )
                },
            );
            classes = classes.child(
                setting(class.label(), Some(class.hint()), control)
                    .when(index > 0, |d| d.border_t_1().border_color(content(0.04))),
            );
        }

        let mut tasks = card();
        for (index, task) in current.tasks.iter().enumerate() {
            let name = task.name.clone();
            let remove = name.clone();
            let control = div()
                .flex()
                .items_center()
                .gap_1()
                .child(level_chips(
                    task_id(index),
                    task.level,
                    cx,
                    move |this, level, cx| {
                        let name = name.clone();
                        this.set_active_autonomy(
                            |a| {
                                if let Some(t) = a.tasks.iter_mut().find(|t| t.name == name) {
                                    t.level = level;
                                }
                            },
                            cx,
                        )
                    },
                ))
                .child(
                    button(("autonomy-task-remove", index), "Remove").on_click(cx.listener(
                        move |this, _, _, cx| {
                            let remove = remove.clone();
                            this.set_active_autonomy(|a| a.tasks.retain(|t| t.name != remove), cx)
                        },
                    )),
                )
                .into_any_element();
            tasks = tasks.child(
                setting(&task.name, None, control)
                    .when(index > 0, |d| d.border_t_1().border_color(content(0.04))),
            );
        }
        let field = self.field(
            NEW_TASK_FIELD,
            "New task category",
            String::new(),
            false,
            cx,
        );
        let room = current.tasks.len() < autonomy::MAX_TASKS;
        tasks = tasks.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .when(!current.tasks.is_empty(), |d| {
                    d.border_t_1().border_color(content(0.04))
                })
                .child(div().flex_1().min_w_0().child(field))
                .child(
                    button("autonomy-task-add", "Add")
                        .when(!room, |d| d.opacity(0.4))
                        .on_click(cx.listener(|this, _, _, cx| this.add_task_category(cx))),
                ),
        );

        let mut rules = card();
        for (index, rule) in HARD_RULES.iter().enumerate() {
            rules = rules.child(
                setting(
                    rule.title,
                    Some(rule.enforced),
                    div()
                        .text_size(px(12.))
                        .text_color(content(0.55))
                        .child("Always on")
                        .into_any_element(),
                )
                .when(index > 0, |d| d.border_t_1().border_color(content(0.04))),
            );
        }

        div()
            .child(heading(
                "Autonomy",
                Some("How far it goes on its own. Observe reads and reports only. Propose prepares a change and asks you on a card in its chat (or on the web app), and runs it only when you approve. Act does it and reports. It applies from its next turn."),
            ))
            .child(card().child(setting(
                "Level",
                Some("For every class below without a level of its own."),
                level_chips("autonomy-level", current.level, cx, |this, level, cx| {
                    this.set_active_autonomy(|a| a.level = level, cx)
                }),
            )))
            .child(heading(
                "Classes",
                Some("Set a kind of app action apart from the level. Reading, its own notes, memory, board and chat cards are allowed at every level."),
            ))
            .child(classes)
            .child(heading(
                "Task categories",
                Some("Name kinds of work, such as review fixes or VPS upgrades. When it says an action belongs to one, that level applies too. A task category can only lower a class's level, never raise it."),
            ))
            .child(tasks)
            .child(heading(
                "Hard rules",
                Some("Always on, at every level. No setting relaxes them. The app asks first when it can see the action, but it catches explicit asks only, so a request spread over several steps can get past it: this is not a guarantee."),
            ))
            .child(rules)
            .into_any_element()
    }
}

fn class_id(class: Class) -> &'static str {
    match class {
        Class::Sessions => "autonomy-class-sessions",
        Class::Terminals => "autonomy-class-terminals",
        Class::Cloud => "autonomy-class-cloud",
        Class::Workspace => "autonomy-class-workspace",
        Class::Today => "autonomy-class-today",
        Class::Habits => "autonomy-class-habits",
        Class::Workflows => "autonomy-class-workflows",
        Class::Messages => "autonomy-class-messages",
        Class::App => "autonomy-class-app",
        Class::Browser => "autonomy-class-browser",
    }
}

fn task_id(index: usize) -> &'static str {
    const IDS: [&str; autonomy::MAX_TASKS] = [
        "autonomy-task-0",
        "autonomy-task-1",
        "autonomy-task-2",
        "autonomy-task-3",
        "autonomy-task-4",
        "autonomy-task-5",
        "autonomy-task-6",
        "autonomy-task-7",
        "autonomy-task-8",
        "autonomy-task-9",
        "autonomy-task-10",
        "autonomy-task-11",
    ];
    IDS.get(index).copied().unwrap_or("autonomy-task-extra")
}
