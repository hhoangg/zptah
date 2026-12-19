//! Settings > Action log: the Mono's audit trail (`mono::action_log`). Every action of the Mono
//! that changes something, newest first: what it did, why and based on what, the hard rule that
//! asked, and who approved it and when. The user filters it by class and outcome; nothing
//! here can change or remove a row. "Show older" reads the page before the oldest row shown, so
//! every row the store still keeps can be reached.
use super::*;
use mono::action_log::{Entry, Filter, Outcome, PAGE_DEFAULT};
use mono::autonomy::Class;

#[derive(Default)]
pub(super) struct ActionLogUi {
    /// The Mono and filter `entries` were read for.
    shown: Option<(String, Option<&'static str>, Option<Outcome>)>,
    entries: Vec<Entry>,
    loading: bool,
    /// Set when a row was written while a read was running: read again when it lands.
    stale: bool,
    pub(super) class: Option<&'static str>,
    pub(super) outcome: Option<Outcome>,
    /// `true` while the rows after the last one shown may not all be loaded.
    more: bool,
    /// An older page is being read.
    older_loading: bool,
    error: Option<String>,
}

impl ActionLogUi {
    fn key(&self, mono: &str) -> (String, Option<&'static str>, Option<Outcome>) {
        (mono.to_owned(), self.class, self.outcome)
    }
}

/// The class chips: all, each class, then the Mono's own notes.
fn class_choices() -> [(Option<&'static str>, usize, &'static str); 12] {
    std::array::from_fn(|i| match i {
        0 => (None, 0, "All"),
        11 => (Some("own"), 11, mono::action_log::class_label("own")),
        i => {
            let class = Class::ALL[i - 1];
            (Some(class.id()), i, class.label())
        }
    })
}

fn outcome_choices() -> [(Option<Outcome>, usize, &'static str); 7] {
    std::array::from_fn(|i| match i {
        0 => (None, 0, "All"),
        i => {
            let outcome = Outcome::ALL[i - 1];
            (Some(outcome), i, outcome.label())
        }
    })
}

fn time_label(at: u64) -> String {
    chrono::DateTime::from_timestamp_millis(at as i64)
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format("%b %-d, %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// The meta line of a row: when, what became of it, its class, and who approved it. A row
/// written before the levels were removed (#316) at another level than Act still names it.
pub(super) fn meta_line(entry: &Entry) -> String {
    let mut parts = vec![time_label(entry.at), entry.outcome.label().to_owned()];
    if entry.level != mono::action_log::Level::Act {
        parts.push(format!("{} level", entry.level.label()));
    }
    parts.push(mono::action_log::class_label(&entry.class).to_owned());
    if let Some(approver) = entry.approver {
        parts.push(match entry.approved_at {
            Some(at) => format!("approved by {} at {}", approver.label(), time_label(at)),
            None => approver.label().to_owned(),
        });
    }
    parts.join(" · ")
}

impl Monos {
    fn ensure_action_log(&mut self, mono: &str, cx: &mut Context<Self>) {
        if self.action_log.shown.as_ref() == Some(&self.action_log.key(mono))
            && !self.action_log.stale
        {
            return;
        }
        self.load_action_log(mono, cx);
    }
    /// A row of `mono` was written: read again if its log is shown.
    pub(super) fn action_log_changed(&mut self, mono: &str, cx: &mut Context<Self>) {
        if self
            .action_log
            .shown
            .as_ref()
            .is_some_and(|(shown, ..)| shown == mono)
        {
            self.action_log.stale = true;
            self.load_action_log(mono, cx);
        }
    }
    fn load_action_log(&mut self, mono: &str, cx: &mut Context<Self>) {
        let key = self.action_log.key(mono);
        if self.action_log.shown.as_ref() != Some(&key) {
            self.action_log.shown = Some(key.clone());
            self.action_log.entries.clear();
            self.action_log.more = false;
            self.action_log.error = None;
        }
        if self.action_log.loading {
            self.action_log.stale = true;
            return;
        }
        self.action_log.loading = true;
        self.action_log.stale = false;
        let filter = Filter {
            class: key.1.map(str::to_owned),
            outcome: key.2,
            before: None,
            limit: PAGE_DEFAULT,
        };
        let store = self.store.clone();
        let target = key.0.clone();
        let task = cx
            .background_executor()
            .spawn(async move { locked(&store)?.mono_actions(&target, &filter) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.action_log.loading = false;
                if this.action_log.shown.as_ref() != Some(&key) {
                    if let Some((mono, ..)) = this.action_log.shown.clone() {
                        this.load_action_log(&mono, cx);
                    }
                    return;
                }
                match result {
                    Ok(newest) => {
                        // Rows written since replace the top; older pages already shown stay.
                        let page_full = newest.len() >= PAGE_DEFAULT;
                        let before = std::mem::take(&mut this.action_log.entries);
                        let merged = mono::action_log::merge_newest(before, newest);
                        if merged.len() <= PAGE_DEFAULT {
                            this.action_log.more = page_full;
                        }
                        this.action_log.entries = merged;
                    }
                    Err(error) => {
                        this.action_log.error = Some(format!("Could not read the log: {error}"))
                    }
                }
                if this.action_log.stale {
                    this.load_action_log(&key.0, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// Reads the page before the oldest row shown and appends it.
    fn load_older_action_log(&mut self, mono: &str, cx: &mut Context<Self>) {
        let key = self.action_log.key(mono);
        let Some(last) = self.action_log.entries.last().map(|e| e.seq) else {
            return;
        };
        if self.action_log.older_loading || self.action_log.shown.as_ref() != Some(&key) {
            return;
        }
        self.action_log.older_loading = true;
        let filter = Filter {
            class: key.1.map(str::to_owned),
            outcome: key.2,
            before: Some(last),
            limit: PAGE_DEFAULT,
        };
        let store = self.store.clone();
        let target = key.0.clone();
        let task = cx
            .background_executor()
            .spawn(async move { locked(&store)?.mono_actions(&target, &filter) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.action_log.older_loading = false;
                if this.action_log.shown.as_ref() != Some(&key) {
                    return;
                }
                match result {
                    Ok(older) => {
                        this.action_log.more = older.len() >= PAGE_DEFAULT;
                        let last = this.action_log.entries.last().map_or(i64::MAX, |e| e.seq);
                        this.action_log
                            .entries
                            .extend(older.into_iter().filter(|e| e.seq < last));
                    }
                    Err(error) => {
                        this.action_log.error = Some(format!("Could not read the log: {error}"))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn action_log_filter(&mut self, mono: String, cx: &mut Context<Self>) {
        self.load_action_log(&mono, cx);
        cx.notify();
    }
    pub(super) fn action_log_page(&mut self, mono: &Mono, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_action_log(&mono.id, cx);
        let shown = self.action_log.shown.as_ref() == Some(&self.action_log.key(&mono.id));
        let entries: Vec<Entry> = if shown {
            self.action_log.entries.clone()
        } else {
            Vec::new()
        };
        let loaded = shown && !self.action_log.loading;
        let more = self.action_log.more;
        let filtered = self.action_log.class.is_some() || self.action_log.outcome.is_some();
        let (by_class, by_outcome) = (mono.id.clone(), mono.id.clone());
        let older = mono.id.clone();
        let rows: Vec<AnyElement> = entries.iter().map(action_log_row).collect();
        div()
            .id("mono-action-log-page")
            .debug_selector(|| "mono-action-log-page".into())
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(Self::settings_page_header("Action log"))
            .child(
                div()
                    .flex_shrink_0()
                    .px_3()
                    .py_2()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(content(0.45))
                            .child(format!(
                                "What {} changed, why, and who approved it. Rows are never edited; they are kept for 180 days.",
                                mono.label()
                            )),
                    )
                    .child(super::panels::chips(
                        "action-log-class",
                        self.action_log.class,
                        class_choices(),
                        cx,
                        move |this, class, cx| {
                            this.action_log.class = class;
                            this.action_log_filter(by_class.clone(), cx);
                        },
                    ))
                    .child(super::panels::chips(
                        "action-log-outcome",
                        self.action_log.outcome,
                        outcome_choices(),
                        cx,
                        move |this, outcome, cx| {
                            this.action_log.outcome = outcome;
                            this.action_log_filter(by_outcome.clone(), cx);
                        },
                    )),
            )
            .when_some(self.action_log.error.clone(), |d, error| {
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
                    .id("mono-action-log-list")
                    .debug_selector(|| "mono-action-log-list".into())
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .when(loaded && rows.is_empty(), |d| {
                        d.child(
                            div()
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
                                .child(icon("shield", 18.))
                                .child(if filtered {
                                    "Nothing matches these filters.".to_owned()
                                } else {
                                    format!(
                                        "Every change {} makes through the app shows up here.",
                                        mono.label()
                                    )
                                }),
                        )
                    })
                    .children(rows)
                    .when(loaded && more, |d| {
                        d.child(
                            super::panels::button("mono-action-log-older", "Show older")
                                .debug_selector(|| "mono-action-log-older".into())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.load_older_action_log(&older, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn action_log_row(entry: &Entry) -> AnyElement {
    let mut notes = Vec::new();
    if let Some(why) = &entry.why {
        notes.push(format!("Why: {why}"));
    }
    if let Some(based_on) = &entry.based_on {
        notes.push(format!("Based on: {based_on}"));
    }
    if let Some(task) = &entry.task {
        notes.push(format!("Task: {task}"));
    }
    if let Some(rule) = entry.rule.as_deref().and_then(mono::autonomy::rule_by_id) {
        notes.push(format!("Hard rule: {}", rule.title));
    }
    if let Some(result) = &entry.result {
        notes.push(format!("Result: {result}"));
    }
    let warn = matches!(
        entry.outcome,
        Outcome::Failed | Outcome::Refused | Outcome::Declined
    );
    let seq = entry.seq;
    super::panels::outlined(div().id(SharedString::from(format!("mono-action-{seq}"))))
        .debug_selector(move || format!("mono-action-{seq}"))
        .w_full()
        .min_w_0()
        .px_2p5()
        .py_2()
        .rounded_md()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(12.))
                .text_color(content(0.9))
                .child(entry.what.clone()),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(if warn {
                    rgb(0xfb2c36).into()
                } else {
                    content(0.5)
                })
                .child(meta_line(entry)),
        )
        .children(notes.into_iter().map(|note| {
            div()
                .text_size(px(11.))
                .line_height(px(16.))
                .text_color(content(0.6))
                .child(note)
        }))
        .into_any_element()
}
