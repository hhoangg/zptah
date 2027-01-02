//! Settings > Integrations > Slack: the listener switch and state, the owner's Dots with one status
//! line each, and the watched threads. Opening a Dot shows its guided setup (`slack_setup`). Every
//! read and check runs on the background executor; a token's value is never read here.
use super::slack_setup::DotPage;
use crate::{
    runtime::{Database, locked},
    settings::{SettingsView, widgets::secondary_button},
    theme::*,
};
use gpui::{AnyElement, Context, SharedString, Task, div, prelude::*, px};
use monocode_core::{
    mono::browser::ardia::{ArdiaProfile, Readiness},
    slack::{
        config,
        dots::Dot,
        setup::{self, Checks},
        socket::{self, Status},
        watch::{Owner, Shared, State, Watch},
    },
};
use std::collections::HashMap;

/// The most watches listed.
const SHOWN_WATCHES: usize = 20;

#[derive(Clone, Debug)]
pub(in crate::settings) struct SlackInfo {
    pub enabled: bool,
    pub dots: Vec<Dot>,
    pub default: String,
    silent: Vec<String>,
    watches: Vec<Watch>,
    pending: usize,
    pub app_id: String,
    /// Who clicked Allow.
    pub installer: String,
    /// The saved user token says who the owner is.
    pub owner_known: bool,
    /// The names of the Monos, by id.
    monos: HashMap<String, String>,
}

#[derive(Default)]
pub(in crate::settings) struct SlackState {
    pub info: Option<Result<SlackInfo, String>>,
    generation: u64,
    task: Option<Task<()>>,
    /// The last check of each Dot, by id.
    checks: HashMap<String, Checks>,
    checks_task: Option<Task<()>>,
    error: Option<String>,
    /// The Dot whose setup is open.
    pub page: Option<DotPage>,
    /// The last `profiles.list` answer.
    pub profiles: Option<Result<Vec<ArdiaProfile>, Readiness>>,
    profiles_task: Option<Task<()>>,
    /// The profile each Dot's sign-in to Slack was checked in, by the Dot's id. Only for this run
    /// of the app: a sign-in ends at any time.
    signed_in: HashMap<String, String>,
    /// The names of the channels the bot can list, by id.
    channels: HashMap<String, String>,
    /// The Dot whose "Remove" in the list waits for a second click.
    removing: Option<String>,
}

fn open(store: &Database) -> Result<Shared, String> {
    Shared::for_store(&*locked(store)?)
}

fn info(state: &State) -> SlackInfo {
    SlackInfo {
        enabled: state.enabled,
        default: state
            .default_dot()
            .map(|d| d.id.clone())
            .unwrap_or_default(),
        silent: state
            .dots
            .iter()
            .filter(|d| state.dot_is_silent(&d.id))
            .map(|d| d.id.clone())
            .collect(),
        dots: state.dots.clone(),
        pending: state.pending.len(),
        watches: state.watches.clone(),
        app_id: state.app_id.clone(),
        installer: state.installer.clone(),
        owner_known: !state.owner_user_id.is_empty(),
        monos: HashMap::new(),
    }
}

/// The saved state, with the Monos' names for its threads.
fn read_info(store: &Database) -> Result<SlackInfo, String> {
    let mut found = open(store)?.read(info)?;
    found.monos = monocode_core::mono::saved_names(&*locked(store)?);
    Ok(found)
}

/// Whose thread it is, by name.
fn thread_owner(info: &SlackInfo, owner: &Owner) -> String {
    match owner {
        Owner::Mono(id) => info
            .monos
            .get(id)
            .cloned()
            .unwrap_or_else(|| "A removed Mono".into()),
        Owner::Session(id) => format!("Session {id}"),
    }
}

/// Why no reply arrives now, if that is so.
fn deaf(enabled: bool) -> Option<String> {
    if !enabled {
        return Some("\"Listen for replies\" is off".into());
    }
    match socket::current_status() {
        Status::Retrying(why) => Some(why),
        // Starting, connected, or a listener that has not looked at the switch yet.
        _ => None,
    }
}

/// How long ago, in words short enough for a list.
fn age(created_at: i64) -> String {
    monocode_core::time::relative(
        created_at.max(0) as u64 * 1000,
        monocode_core::time::now_ms(),
    )
}

/// Where a watched thread is: its Dot, or the channel's name. Never an id.
fn thread_place(info: &SlackInfo, channels: &HashMap<String, String>, watch: &Watch) -> String {
    let of = |id: &String| info.dots.iter().find(|d| d.id == *id);
    if let Some(dot) = watch.dot.as_ref().and_then(of) {
        return dot.name.clone();
    }
    match channels.get(&watch.channel) {
        Some(name) => format!("#{name}"),
        // Its Dot was removed, or it is from before a thread kept its Dot.
        None if watch.dot.is_some() || watch.asked.is_some() => "earlier Dot".into(),
        None if info.dots.iter().any(|d| d.channel == watch.channel) => "earlier Dot".into(),
        None if watch.dm_user.is_some() || watch.channel.starts_with('D') => {
            "direct message".into()
        }
        None => "unknown channel".into(),
    }
}

/// A text of the page. It wraps in a row of controls too, where it is never wider than the row.
pub(super) fn slack_text(text: impl Into<SharedString>, strong: bool) -> AnyElement {
    let text = text.into();
    let start: String = text.chars().take(24).collect();
    div()
        .debug_selector(move || format!("slack-text:{start}"))
        .min_w_0()
        .max_w_full()
        .text_size(px(12.))
        .text_color(content(if strong { 0.7 } else { 0.5 }))
        .child(text)
        .into_any_element()
}

/// A block of the card that is no row: it keeps the rows' inner space and rule.
fn card_block(id: &'static str) -> gpui::Div {
    div()
        .debug_selector(move || id.into())
        .w_full()
        .flex()
        .flex_col()
        .px_4()
        .py(px(14.))
        .border_t_1()
        .border_color(content(0.05))
}

impl SettingsView {
    pub(super) fn slack_store(&self) -> Option<Database> {
        self.ctx.store.as_ref().map(|handle| handle.0.clone())
    }

    /// Reads Ardia's profiles for the picker. It never launches Ardia.
    pub(in crate::settings) fn refresh_dot_profiles(&mut self, cx: &mut Context<Self>) {
        let Some(ops) = self.profile_ops.clone() else {
            return;
        };
        let work = cx
            .background_executor()
            .spawn(async move { ops.ardia_profiles() });
        self.slack.profiles_task = Some(cx.spawn(async move |this, cx| {
            let profiles = work.await;
            let _ = this.update(cx, |this, cx| {
                this.slack.profiles = Some(profiles);
                cx.notify();
            });
        }));
    }

    /// The page was opened: everything is read and every Dot checked.
    pub(in crate::settings) fn refresh_slack(&mut self, cx: &mut Context<Self>) {
        self.refresh_dot_profiles(cx);
        self.refresh_slack_info(cx);
        self.check_dots(cx);
    }

    /// Reads the saved state again.
    pub(super) fn refresh_slack_info(&mut self, cx: &mut Context<Self>) {
        self.slack.generation += 1;
        let generation = self.slack.generation;
        let Some(store) = self.slack_store() else {
            return;
        };
        let work = cx
            .background_executor()
            .spawn(async move { read_info(&store) });
        self.slack.task = Some(cx.spawn(async move |this, cx| {
            let info = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.slack.generation == generation {
                    this.slack.info = Some(info);
                    cx.notify();
                }
            });
        }));
    }

    /// Checks every Dot for its status line. Only when the page opens and after a change, never on
    /// a timer.
    fn check_dots(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.slack_store() else {
            return;
        };
        let ops = self.profile_ops.clone();
        let work = cx.background_executor().spawn(async move {
            let ctx = monocode_core::slack::actions::Context::for_store(&*locked(&store)?)?;
            let profiles = || match &ops {
                Some(ops) => ops.ardia_profiles().map_err(|why| why.message()),
                None => monocode_core::slack::browser_send::profiles(),
            };
            let state = ctx.shared.snapshot();
            // Only threads without a Dot of the list are shown by their channel.
            let named = |w: &Watch| {
                w.dot
                    .as_ref()
                    .is_some_and(|id| state.dot_by_id(id).is_some())
            };
            let channels = (!state.watches.iter().all(named))
                .then(|| setup::channels(&ctx).ok())
                .flatten();
            let found = state
                .dots
                .iter()
                .filter(|dot| dot.enabled)
                .map(|dot| (dot.id.clone(), setup::check(&ctx, Some(dot), &profiles)))
                .collect();
            Ok::<(HashMap<String, Checks>, _), String>((found, channels))
        });
        self.slack.checks_task = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok((found, channels)) = found {
                    this.slack.checks = found;
                    this.note_channels(channels.as_deref().unwrap_or_default());
                }
                this.refresh_slack_info(cx);
            });
        }));
    }

    /// The open Dot's page checked its rows: the status line follows.
    pub(super) fn note_checks(&mut self, id: String, checks: Checks) {
        self.slack.checks.insert(id, checks);
    }

    pub(super) fn note_channels(&mut self, list: &[(String, String)]) {
        self.slack.channels.extend(list.iter().cloned());
    }

    /// Whether the sign-in to Slack was checked in the profile this Dot uses now.
    pub(super) fn signed_in(&self, dot: &Dot) -> bool {
        self.slack.signed_in.get(&dot.id) == Some(&dot.browser_profile)
    }

    /// What "Check sign-in" found for a Dot in `profile`.
    pub fn note_sign_in(&mut self, dot: &str, profile: &str, works: bool, cx: &mut Context<Self>) {
        if works {
            self.slack.signed_in.insert(dot.into(), profile.into());
        } else {
            self.slack.signed_in.remove(dot);
        }
        cx.notify();
    }

    /// "Remove" in the list: the second click removes the Dot and its threads.
    fn remove_listed_dot(&mut self, id: String, cx: &mut Context<Self>) {
        if self.slack.removing.as_ref() != Some(&id) {
            self.slack.removing = Some(id);
            cx.notify();
            return;
        }
        self.slack.removing = None;
        if self.slack.page.as_ref().is_some_and(|p| p.id == id) {
            self.slack.page = None;
        }
        self.change_slack(move |s| s.remove_dot(&id), cx);
    }

    /// Changes the saved state and shows the result.
    pub(super) fn change_slack(
        &mut self,
        change: impl FnOnce(&mut State) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.slack_store() else {
            return;
        };
        let work = cx
            .background_executor()
            .spawn(async move { open(&store)?.update(change) });
        cx.spawn(async move |this, cx| {
            let saved = work.await;
            let _ = this.update(cx, |this, cx| {
                this.slack.error = saved.err();
                this.refresh_slack_info(cx);
            });
        })
        .detach();
    }

    fn add_dot(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.slack_store() else {
            return;
        };
        let work = cx.background_executor().spawn(async move {
            let shared = open(&store)?;
            let made = config::configure(&shared, &serde_json::json!({"new": true}))?;
            let id = made["dot"]["id"].as_str().unwrap_or_default().to_owned();
            Ok::<_, String>((
                read_info(&store)?,
                shared.snapshot().dot_by_id(&id).cloned(),
            ))
        });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| {
                match made {
                    Ok((info, dot)) => {
                        this.slack.error = None;
                        this.slack.info = Some(Ok(info));
                        if let Some(dot) = dot {
                            this.open_dot(&dot, cx);
                        }
                    }
                    Err(error) => this.slack.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn small_button(
        &self,
        id: String,
        label: &'static str,
        cx: &mut Context<Self>,
        click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let selector = id.clone();
        secondary_button(SharedString::from(id), label, false, false)
            .debug_selector(move || selector)
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| click(this, cx)))
            .into_any_element()
    }

    /// One Dot of the list: its name and state, and what can be done with it.
    fn dot_line(
        &self,
        info: &SlackInfo,
        dot: &Dot,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let opened = self.slack.page.as_ref().is_some_and(|p| p.id == dot.id);
        let (good, status) = match self.slack.checks.get(&dot.id) {
            Some(checks) => setup::status_line(
                dot,
                info.silent.contains(&dot.id),
                checks,
                deaf(info.enabled).as_deref(),
            ),
            None if !dot.enabled => setup::status_line(dot, false, &[], None),
            None => (true, "Checking…".into()),
        };
        let name = if info.default == dot.id && info.dots.len() > 1 {
            format!("{} (default)", dot.name)
        } else {
            dot.name.clone()
        };
        let mut buttons = Vec::new();
        // One that is not set up yet can not be used: it is set up, or removed.
        let set_up = dot.set_up();
        if set_up && info.default != dot.id {
            let id = dot.id.clone();
            buttons.push(self.small_button(
                format!("slack-default-{ix}"),
                "Make default",
                cx,
                move |this, cx| {
                    let id = id.clone();
                    this.change_slack(move |s| s.default_dot = id, cx)
                },
            ));
        }
        let (id, on) = (dot.id.clone(), dot.enabled);
        let switch = self.small_button(
            format!("slack-enabled-{ix}"),
            if on { "Turn off" } else { "Turn on" },
            cx,
            move |this, cx| {
                let id = id.clone();
                this.change_slack(
                    move |s| {
                        if let Some(dot) = s.dots.iter_mut().find(|d| d.id == id) {
                            dot.enabled = !on;
                        }
                    },
                    cx,
                );
                this.check_dots(cx);
            },
        );
        if set_up {
            buttons.push(switch);
        } else {
            let id = dot.id.clone();
            let sure = self.slack.removing.as_ref() == Some(&dot.id);
            buttons.push(self.small_button(
                format!("slack-remove-{ix}"),
                if sure { "Really remove?" } else { "Remove" },
                cx,
                move |this, cx| this.remove_listed_dot(id.clone(), cx),
            ));
        }
        let shown = dot.clone();
        buttons.push(self.small_button(
            format!("slack-open-{ix}"),
            if opened { "Close" } else { "Set up" },
            cx,
            move |this, cx| {
                if opened {
                    this.slack.page = None;
                    this.check_dots(cx);
                    cx.notify();
                } else {
                    this.open_dot(&shown, cx);
                }
            },
        ));
        div()
            .flex()
            .items_center()
            .gap_3()
            .py_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(content(0.9))
                            .child(name),
                    )
                    .child(
                        div()
                            .debug_selector(move || format!("slack-status-{ix}"))
                            .text_size(px(12.))
                            .text_color(if good {
                                content(0.5)
                            } else {
                                gpui::rgb(0xfbbf24).into()
                            })
                            .child(status),
                    ),
            )
            .children(buttons)
            .into_any_element()
    }

    fn watch_lines(&self, info: &SlackInfo, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().w_full().flex().flex_col().gap_1();
        if info.watches.is_empty() {
            return list
                .child(slack_text(
                    "None. A thread is watched when a Mono or session writes in it.",
                    false,
                ))
                .into_any_element();
        }
        let now = (monocode_core::time::now_ms() / 1000) as i64;
        for (ix, watch) in info.watches.iter().rev().take(SHOWN_WATCHES).enumerate() {
            let asked = watch.asked.as_ref();
            let state = if asked.is_some_and(|a| a.silent) {
                "no answer"
            } else if watch.slow(now) {
                "posted by the bot: Dot may never answer"
            } else if watch.answered() {
                "answered"
            } else if asked.is_some() {
                "waiting"
            } else {
                "watching"
            };
            let text = format!(
                "{} · {} · {} · {state}",
                thread_owner(info, &watch.owner),
                thread_place(info, &self.slack.channels, watch),
                age(watch.created_at),
            );
            let (channel, thread) = (watch.channel.clone(), watch.thread_ts.clone());
            list = list.child(
                div()
                    .debug_selector(move || format!("slack-thread-{ix}"))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(slack_text(text, true)))
                    .child(self.small_button(
                        format!("slack-forget-{ix}"),
                        "Remove",
                        cx,
                        move |this, cx| {
                            let (channel, thread) = (channel.clone(), thread.clone());
                            this.change_slack(
                                move |s| {
                                    s.forget_thread(&channel, &thread);
                                },
                                cx,
                            )
                        },
                    )),
            );
        }
        let mut all = div().flex().flex_wrap().gap_2().pt_1();
        if info.watches.iter().any(Watch::answered) {
            all = all.child(self.small_button(
                "slack-forget-answered".into(),
                "Remove answered",
                cx,
                |this, cx| {
                    this.change_slack(
                        |s| {
                            s.forget_answered();
                        },
                        cx,
                    )
                },
            ));
        }
        for (ix, dot) in info.dots.iter().enumerate() {
            if !info.watches.iter().any(|w| w.dot.as_ref() == Some(&dot.id)) {
                continue;
            }
            let id = dot.id.clone();
            let label: SharedString = format!("Remove all of {}", dot.name).into();
            all = all.child(
                secondary_button(("slack-forget-dot", ix), label.clone(), false, false)
                    .debug_selector(move || format!("slack-forget-dot-{ix}"))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let id = id.clone();
                        this.change_slack(
                            move |s| {
                                s.forget_dot_threads(&id);
                            },
                            cx,
                        )
                    })),
            );
        }
        list.child(all).into_any_element()
    }

    /// The Slack group of the Integrations page.
    pub(in crate::settings) fn slack_group(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let info = match &self.slack.info {
            Some(Ok(info)) => info.clone(),
            other => {
                let text = match other {
                    Some(Err(error)) => slack_text(error.clone(), true),
                    _ => slack_text("Checking…", false),
                };
                let row = self.row(None, true, "Status", None, vec![text]);
                return self.slack_card(vec![row]);
            }
        };
        let status = socket::current_status().label();
        let mut rows = vec![self.row(
            None,
            true,
            "Listen for replies",
            Some(format!("Hears replies in watched threads while the app runs and hands each to its session or Mono. Now: {status}.").into()),
            vec![self.toggle("slack-enabled", "Listen for replies", info.enabled, false, cx, |this, on, cx| {
                this.change_slack(move |s| s.enabled = on, cx)
            })],
        )];
        let mut dots = card_block("slack-dots");
        dots = dots
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(content(0.9))
                    .child("Dots"),
            )
            .child(slack_text(
                "Your ChatGPT agents in Slack that Monos hand coding work to, one thread per task.",
                false,
            ))
            .child(
                div()
                    .debug_selector(|| "slack-dot-soul-note".into())
                    .child(slack_text(
                        "Monos get rules about their Dot from here. Text about Dot that you wrote in a Mono's soul still wins; you can remove it.",
                        false,
                    )),
            );
        for (ix, dot) in info.dots.iter().enumerate() {
            dots = dots.child(self.dot_line(&info, dot, ix, cx));
            if self.slack.page.as_ref().is_some_and(|p| p.id == dot.id) {
                dots = dots.children(self.dot_page(cx));
            }
        }
        dots = dots
            .child(div().flex().pt_1().child(self.small_button(
                "slack-add-dot".into(),
                "Add Dot",
                cx,
                Self::add_dot,
            )))
            .children(
                self.slack
                    .error
                    .clone()
                    .map(|error| crate::cloud_dialog_ui::alert("slack-error", error)),
            );
        rows.push(dots.into_any_element());
        let pending = if info.pending == 0 {
            String::new()
        } else {
            format!(" {} message(s) wait for delivery.", info.pending)
        };
        let title = card_block("slack-threads")
            .gap_1()
            .child(div().text_size(px(13.)).text_color(content(0.9)).child("Watched threads"))
            .child(slack_text(
                format!("{} thread(s).{pending} Removing one only stops zptah from listening to it; nothing is deleted in Slack.", info.watches.len()),
                false,
            ))
            .child(self.watch_lines(&info, cx));
        rows.push(title.into_any_element());
        self.slack_card(rows)
    }

    fn slack_card(&self, rows: Vec<AnyElement>) -> AnyElement {
        self.group(
            Some("slack"),
            false,
            div().flex().items_center().gap_2().child("Slack"),
            Some("Lets Monos and sessions post to Slack and get replies back, for example to hand work to a ChatGPT Dot. Setup: docs/integrations/slack.md.".into()),
            None,
            rows,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watched_thread_says_the_name_of_its_mono() {
        let mut found = info(&State::default());
        found.monos.insert("mono-1".into(), "Rocket".into());
        let owner = |id: &str| thread_owner(&found, &Owner::Mono(id.into()));
        assert_eq!(owner("mono-1"), "Rocket");
        assert_eq!(owner("mono-gone"), "A removed Mono");
        assert_eq!(thread_owner(&found, &Owner::Session(7)), "Session 7");
    }

    #[test]
    fn a_watched_thread_never_shows_a_channel_id() {
        let mut found = info(&State::default());
        found.dots = vec![Dot {
            id: "dot-1".into(),
            channel: "C0000DOT".into(),
            ..Dot::named("Coder")
        }];
        let names = HashMap::from([("C0000NAMED".to_owned(), "general".to_owned())]);
        let place = |channel: &str, dot: Option<&str>| {
            let watch = Watch {
                channel: channel.into(),
                thread_ts: "1.0".into(),
                owner: Owner::Session(1),
                dm_user: None,
                created_at: 0,
                slow_until: None,
                dot: dot.map(str::to_owned),
                asked: None,
            };
            thread_place(&found, &names, &watch)
        };
        assert_eq!(place("C0000DOT", Some("dot-1")), "Coder");
        assert_eq!(place("C0000NAMED", None), "#general");
        assert_eq!(place("C0000GONE", Some("dot-gone")), "earlier Dot");
        assert_eq!(place("C0000DOT", None), "earlier Dot");
        assert_eq!(place("D0000DM", None), "direct message");
        assert_eq!(place("C0000GONE", None), "unknown channel");
    }
}
