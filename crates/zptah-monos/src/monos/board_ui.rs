//! The "Mono tasks" tab: the Mono's task board (`mono::board`), which the user can read and
//! edit. Items waiting for the user's decision come first; the user marks items done, reopens,
//! reprioritizes or deletes them and leaves notes for the Mono. Every change is an event the
//! store appends, the same path the PWA's `mono.boardUpdate` takes.
use super::*;
use mono::board::{self, Item, Priority, State, UserAction};
use monocode_core::time::now_ms;

#[derive(Default)]
pub(super) struct BoardUi {
    /// The Mono whose items `items` holds.
    mono: Option<String>,
    items: Vec<Item>,
    /// How many closed items the Mono has; `items` holds only the newest few.
    closed_total: usize,
    loading: bool,
    /// Set when the board changed while a load was running: load again when it lands.
    stale: bool,
    pub(super) show_closed: bool,
    /// The item whose note editor is open.
    pub(super) note_for: Option<String>,
    /// The item whose Delete was clicked once; a second click deletes it.
    delete_for: Option<String>,
    pub(super) error: Option<String>,
}

impl BoardUi {
    /// Open items of `mono`, when they are loaded.
    pub(super) fn open_count(&self, mono: &str) -> usize {
        if self.mono.as_deref() != Some(mono) {
            return 0;
        }
        self.items.iter().filter(|i| i.open()).count()
    }
    pub(super) fn items(&self, mono: &str) -> Option<&[Item]> {
        (self.mono.as_deref() == Some(mono)).then_some(self.items.as_slice())
    }
}

/// The lanes of the tab, in order, with what goes in each.
fn lane(item: &Item) -> usize {
    if !item.open() {
        4
    } else if item.needs_user() {
        0
    } else {
        match item.state {
            State::Doing => 1,
            State::Waiting => 2,
            _ => 3,
        }
    }
}
const LANES: [&str; 5] = [
    "Waiting for your decision",
    "In progress",
    "Waiting",
    "To do",
    "Closed",
];

impl Monos {
    /// Loads the board of `mono` unless it is already loaded (or loading).
    pub(super) fn ensure_board(&mut self, mono: &str, cx: &mut Context<Self>) {
        if self.board.mono.as_deref() == Some(mono) && !self.board.stale {
            return;
        }
        self.load_board(mono, cx);
    }
    /// The Mono's board changed (its own tool call, the user, a phone): reload it if shown.
    pub fn board_changed(&mut self, mono: &str, cx: &mut Context<Self>) {
        if self.board.mono.as_deref() == Some(mono) {
            self.board.stale = true;
            self.load_board(mono, cx);
        }
    }
    fn load_board(&mut self, mono: &str, cx: &mut Context<Self>) {
        if self.board.mono.as_deref() != Some(mono) {
            self.board.mono = Some(mono.to_owned());
            self.board.items.clear();
            self.board.closed_total = 0;
            self.board.delete_for = None;
            self.board.note_for = None;
            self.board.error = None;
            self.board.loading = false;
        }
        if self.board.loading {
            self.board.stale = true;
            return;
        }
        self.board.loading = true;
        self.board.stale = false;
        let store = self.store.clone();
        let id = mono.to_owned();
        let target = id.clone();
        let task = cx
            .background_executor()
            .spawn(async move { locked(&store)?.mono_board_view(&target, board::SHOWN_CLOSED) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.board.mono.as_deref() != Some(id.as_str()) {
                    return;
                }
                this.board.loading = false;
                match result {
                    Ok((mut items, closed)) => {
                        board::sort(&mut items);
                        this.board.items = items;
                        this.board.closed_total = closed;
                    }
                    Err(error) => {
                        this.board.error = Some(format!("Could not load the task board: {error}"))
                    }
                }
                if this.board.stale {
                    this.load_board(&id, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// Applies the user's change off the UI thread, then reloads the board.
    pub(super) fn board_user_action(
        &mut self,
        mono: &str,
        item: &str,
        action: UserAction,
        cx: &mut Context<Self>,
    ) {
        let store = self.store.clone();
        let (mono, item) = (mono.to_owned(), item.to_owned());
        let target = (mono.clone(), item);
        let task = cx.background_executor().spawn(async move {
            board::user_action(&*locked(&store)?, &target.0, &target.1, action, now_ms())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.board.error = result.err();
                this.board_changed(&mono, cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn board_page(&mut self, mono: &Mono, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_board(&mono.id, cx);
        let items: Vec<Item> = self
            .board
            .items(&mono.id)
            .map(<[Item]>::to_vec)
            .unwrap_or_default();
        let open = items.iter().filter(|i| i.open()).count();
        let closed = self.board.closed_total;
        let show_closed = self.board.show_closed;
        let mut lanes: Vec<Vec<Item>> = vec![Vec::new(); LANES.len()];
        for item in items {
            lanes[lane(&item)].push(item);
        }
        let mut sections = Vec::new();
        for (index, items) in lanes.into_iter().enumerate() {
            if items.is_empty() || (index == 4 && !show_closed) {
                continue;
            }
            let mut rows = Vec::new();
            for item in &items {
                rows.push(self.board_row(mono, item, cx));
            }
            sections.push(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .px_2()
                            .text_size(px(11.))
                            .text_color(if index == 0 {
                                accent_color()
                            } else {
                                content(0.4)
                            })
                            .child(format!("{} · {}", LANES[index], items.len())),
                    )
                    .children(rows),
            );
        }
        let loaded = self.board.items(&mono.id).is_some() && !self.board.loading;
        div()
            .id("mono-board-page")
            .debug_selector(|| "mono-board-page".into())
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(36.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(11.))
                    .text_color(content(0.45))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("{open} open · work {} tracks, not memory", mono.label())),
                    )
                    .when(closed > 0, |d| {
                        d.child(
                            super::panels::button(
                                "mono-board-closed",
                                if show_closed {
                                    "Hide closed".to_owned()
                                } else {
                                    format!("Show closed ({closed})")
                                },
                            )
                            .debug_selector(|| "mono-board-closed".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.board.show_closed = !this.board.show_closed;
                                cx.notify();
                            })),
                        )
                    }),
            )
            .when_some(self.board.error.clone(), |d, error| {
                d.child(
                    div()
                        .px_3()
                        .pb_1()
                        .text_size(px(11.))
                        .text_color(rgb(0xfb2c36))
                        .child(error),
                )
            })
            .child(
                div()
                    .id("mono-board-list")
                    .debug_selector(|| "mono-board-list".into())
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .when(loaded && open == 0 && !(show_closed && closed > 0), |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_h(px(160.))
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap_3()
                                .px_6()
                                .py_10()
                                .text_center()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(content(0.55))
                                .child(icon("queue-list", 18.))
                                .child(format!(
                                    "{} keeps its open work here: PRs waiting for CI or review, and anything waiting for your decision.",
                                    mono.label()
                                )),
                        )
                    })
                    .children(sections),
            )
            .into_any_element()
    }
    fn board_row(&mut self, mono: &Mono, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let id = item.id.clone();
        let open = item.open();
        let mut meta = Vec::new();
        if item.needs_user() {
            meta.push("waiting for you".to_owned());
        } else if let Some(on) = &item.waiting_on {
            meta.push(format!("waiting on {on}"));
        }
        if let Some(at) = &item.check_at {
            meta.push(format!("check {}", at.replace('T', " ")));
        }
        if item.priority != Priority::Normal {
            meta.push(format!("{} priority", item.priority.as_str()));
        }
        if !open {
            meta.push(item.state.as_str().to_owned());
        }
        meta.extend(item.links.iter().take(2).cloned());
        let label = mono.label();
        let notes: Vec<_> = item
            .notes
            .iter()
            .rev()
            .take(2)
            .rev()
            .map(|n| {
                let who = match n.by {
                    board::By::User => "You",
                    board::By::Mono => label.as_str(),
                    board::By::Habit => "Habit run",
                };
                format!("{who}: {}", n.body)
            })
            .collect();
        let confirm_delete = self.board.delete_for.as_deref() == Some(id.as_str());
        let editor = (self.board.note_for.as_deref() == Some(id.as_str()))
            .then(|| self.board_note_editor(mono, &id, cx));
        let next = match item.priority {
            Priority::Normal => Priority::High,
            Priority::High => Priority::Low,
            Priority::Low => Priority::Normal,
        };
        let mono_id = mono.id.clone();
        let (done, reopen, priority, delete, note) =
            (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
        let (m1, m2, m3, m4) = (mono_id.clone(), mono_id.clone(), mono_id.clone(), mono_id);
        super::panels::outlined(div().id(SharedString::from(format!("mono-board-{id}"))))
            .debug_selector({
                let id = id.clone();
                move || format!("mono-board-{id}")
            })
            .group("mono-board-item")
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2p5()
                    .px(px(10.))
                    .py_2()
                    .child(
                        div()
                            .size(px(28.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_md()
                            .bg(content(0.06))
                            .child(
                                icon(if open { "circle-dot" } else { "check-circle" }, 14.)
                                    .text_color(if item.needs_user() {
                                        accent_color()
                                    } else {
                                        content(if open { 0.6 } else { 0.3 })
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(20.))
                                    .text_color(content(if open { 0.85 } else { 0.45 }))
                                    .when(!open, |d| d.line_through())
                                    .child(item.title.clone()),
                            )
                            .when(!meta.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .line_height(px(16.))
                                        .truncate()
                                        .text_color(content(0.4))
                                        .child(meta.join(" · ")),
                                )
                            })
                            .children(notes.into_iter().map(|n| {
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(content(0.55))
                                    .child(n)
                            })),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .opacity(0.)
                            .group_hover("mono-board-item", |s| s.opacity(1.))
                            .when(open, |d| {
                                d.child(
                                    super::scheduler::habit_icon_button(
                                        SharedString::from(format!("mono-board-done-{id}")),
                                        "Mark done",
                                        "check",
                                    )
                                    .debug_selector({
                                        let id = id.clone();
                                        move || format!("mono-board-done-{id}")
                                    })
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.board_user_action(&m1, &done, UserAction::Done, cx)
                                        },
                                    )),
                                )
                                .child(
                                    super::scheduler::habit_icon_button(
                                        SharedString::from(format!("mono-board-priority-{id}")),
                                        "Change priority",
                                        "zap",
                                    )
                                    .debug_selector({
                                        let id = id.clone();
                                        move || format!("mono-board-priority-{id}")
                                    })
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.board_user_action(
                                                &m2,
                                                &priority,
                                                UserAction::Priority(next),
                                                cx,
                                            )
                                        },
                                    )),
                                )
                            })
                            .when(!open, |d| {
                                d.child(
                                    super::scheduler::habit_icon_button(
                                        SharedString::from(format!("mono-board-reopen-{id}")),
                                        "Reopen",
                                        "rotate-ccw",
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.board_user_action(
                                                &m4,
                                                &reopen,
                                                UserAction::Reopen,
                                                cx,
                                            )
                                        },
                                    )),
                                )
                            })
                            .child(
                                super::scheduler::habit_icon_button(
                                    SharedString::from(format!("mono-board-note-{id}")),
                                    "Add a note for the Mono",
                                    "message-square",
                                )
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("mono-board-note-{id}")
                                })
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.board.note_for = Some(note.clone());
                                        let key = format!("board-note:{note}");
                                        let field =
                                            this.field(&key, "Note", String::new(), false, cx);
                                        field.update(cx, |f, cx| f.set_text(String::new(), cx));
                                        window.focus(&field.focus_handle(cx), cx);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                super::scheduler::habit_icon_button(
                                    SharedString::from(format!("mono-board-delete-{id}")),
                                    if confirm_delete {
                                        "Click again to delete"
                                    } else {
                                        "Delete"
                                    },
                                    if confirm_delete { "check" } else { "trash" },
                                )
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("mono-board-delete-{id}")
                                })
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if this.board.delete_for.as_deref() == Some(delete.as_str())
                                        {
                                            this.board.delete_for = None;
                                            this.board_user_action(
                                                &m3,
                                                &delete,
                                                UserAction::Delete,
                                                cx,
                                            );
                                        } else {
                                            this.board.delete_for = Some(delete.clone());
                                            cx.notify();
                                        }
                                    },
                                )),
                            ),
                    ),
            )
            .children(editor.map(|e| div().px(px(10.)).pb_2().child(e)))
            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape"
                    && (this.board.note_for.is_some() || this.board.delete_for.is_some())
                {
                    this.board.note_for = None;
                    this.board.delete_for = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .into_any_element()
    }
    fn board_note_editor(&mut self, mono: &Mono, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let key = format!("board-note:{id}");
        let editor = self.field(&key, "Note", String::new(), false, cx);
        editor.update(cx, |f, cx| {
            f.set_placeholder("A note for the Mono, then Enter", cx)
        });
        if self.field_blurs.insert(editor.entity_id()) {
            let (mono, item, field) = (mono.id.clone(), id.to_owned(), key.clone());
            self.observations.push(cx.subscribe(
                &editor,
                move |this, _, _: &input::Submitted, cx| {
                    this.commit_board_note(&mono, &item, &field, cx)
                },
            ));
        }
        div()
            .id(SharedString::from(format!("mono-board-note-editor-{id}")))
            .debug_selector({
                let id = id.to_owned();
                move || format!("mono-board-note-editor-{id}")
            })
            .rounded_md()
            .bg(content(0.05))
            .px_2()
            .py(px(5.))
            .text_color(content(0.9))
            .child(editor)
            .into_any_element()
    }
    fn commit_board_note(&mut self, mono: &str, item: &str, key: &str, cx: &mut Context<Self>) {
        if self.board.note_for.as_deref() != Some(item) {
            return;
        }
        let text = self.value(key, cx).trim().to_owned();
        self.board.note_for = None;
        if let Some(field) = self.fields.get(key) {
            field.update(cx, |f, cx| f.set_text(String::new(), cx));
        }
        if !text.is_empty() {
            self.board_user_action(mono, item, UserAction::Note(text), cx);
        }
        cx.notify();
    }
}
