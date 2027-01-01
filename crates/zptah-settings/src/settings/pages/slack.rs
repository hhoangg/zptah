//! Settings > Integrations > Slack: whether the two tokens are in the vault (never their values),
//! the listener switch and state, Test connection with the bot identity, and the watched threads.
//! Every read and the test run on the background executor.
use crate::{
    ardia_profiles::{NewProfileDialog, NewProfileEvent, new_profile_button, unavailable},
    cloud_dialog_ui::{field_box, labelled},
    input::{self, Input},
    runtime::{Database, locked},
    settings::{SettingsView, widgets::secondary_button},
    theme::*,
};
use gpui::{
    AnyElement, Context, Entity, SharedString, Subscription, Task, Window, div, prelude::*, px,
};
use monocode_core::{
    mono::{
        browser::ardia::{ArdiaProfile, Readiness},
        vault::Vault,
    },
    slack::{
        self, APP_TOKEN_ENTRY, BOT_TOKEN_ENTRY, TokenStatus,
        browser_send::pick_profile,
        watch::{BotIdentity, DotConfig, Shared, Watch},
    },
};

/// The most watches listed.
const SHOWN_WATCHES: usize = 20;

#[derive(Clone, Debug)]
pub(in crate::settings) struct SlackInfo {
    tokens: TokenStatus,
    enabled: bool,
    identity: Option<BotIdentity>,
    watches: Vec<Watch>,
    pending: usize,
    dot: DotConfig,
    user_token: bool,
}

#[derive(Default)]
pub(in crate::settings) struct SlackState {
    info: Option<Result<SlackInfo, String>>,
    /// The last Test connection: the identity line or the error.
    test: Option<Result<String, String>>,
    testing: bool,
    generation: u64,
    task: Option<Task<()>>,
    test_task: Option<Task<()>>,
    /// The Dot contact form, made on first show and filled once from the saved contact.
    dot_inputs: Option<DotInputs>,
    dot_filled: bool,
    dot_saved: Option<Result<String, String>>,
    dot_task: Option<Task<()>>,
    /// The Ardia profile chosen in the form: a name or an id, empty for the only one. It is sent
    /// only when it differs from the saved one, so saving never changes a profile left alone.
    dot_profile: String,
    dot_profile_saved: String,
    /// The last `profiles.list` answer.
    profiles: Option<Result<Vec<ArdiaProfile>, Readiness>>,
    profiles_task: Option<Task<()>>,
    new_profile: Option<(Entity<NewProfileDialog>, Subscription)>,
    created: Option<String>,
}

pub(in crate::settings) struct DotInputs {
    user: Entity<Input>,
    channel: Entity<Input>,
    instructions: Entity<Input>,
    _subscriptions: Vec<Subscription>,
}

fn open(store: &Database) -> Result<(Vault, Shared), String> {
    let store = locked(store)?;
    Ok((Vault::for_store(&store)?, Shared::for_store(&store)?))
}

fn load(store: &Database) -> Result<SlackInfo, String> {
    let (vault, shared) = open(store)?;
    let state = shared.snapshot();
    Ok(SlackInfo {
        tokens: slack::token_status(&vault),
        enabled: state.enabled,
        identity: state.identity,
        pending: state.pending.len(),
        watches: state.watches,
        dot: state.dot,
        user_token: vault.find(slack::USER_TOKEN_ENTRY).ok().flatten().is_some(),
    })
}

fn identity_line(me: &BotIdentity) -> String {
    let name = if me.name.is_empty() { "bot" } else { &me.name };
    if me.team.is_empty() {
        format!("@{name} ({})", me.user_id)
    } else {
        format!("@{name} ({}) in {}", me.user_id, me.team)
    }
}

impl SettingsView {
    fn slack_store(&self) -> Option<Database> {
        self.ctx.store.as_ref().map(|handle| handle.0.clone())
    }

    /// Reads Ardia's profiles for the Dot picker. It never launches Ardia.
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

    /// The Name field of the open "New Ardia profile" dialog (tests type into it).
    #[cfg(any(test, feature = "test-support"))]
    pub fn dot_new_profile_name(&self, cx: &gpui::App) -> Option<Entity<Input>> {
        self.slack
            .new_profile
            .as_ref()
            .map(|(dialog, _)| dialog.read(cx).name_field())
    }

    /// Opens the shared dialog. A new profile is never selected for Dot by itself.
    fn open_dot_new_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ops) = self.profile_ops.clone() else {
            return;
        };
        let dialog = cx.new(|cx| NewProfileDialog::new(ops, window, cx));
        let events = cx.subscribe(&dialog, |this, _, event: &NewProfileEvent, cx| {
            match event {
                NewProfileEvent::Created(made) => {
                    this.slack.created = Some(made.name.clone());
                    this.slack.new_profile = None;
                    // Reads the saved contact again: its profile may just have been pinned.
                    this.refresh_slack(cx);
                }
                NewProfileEvent::Failed => this.refresh_dot_profiles(cx),
                NewProfileEvent::Closed => this.slack.new_profile = None,
            }
            cx.notify();
        });
        self.slack.created = None;
        self.slack.new_profile = Some((dialog, events));
        cx.notify();
    }

    /// The picker and "New Ardia profile…". A saved value Ardia did not list stays as a choice.
    fn dot_profile_row(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.slack.dot_profile.clone();
        let listed = match &self.slack.profiles {
            Some(Ok(list)) => list.as_slice(),
            _ => &[],
        };
        let chosen = (!current.is_empty())
            .then(|| pick_profile(&current, listed).ok())
            .flatten();
        let mut options: Vec<(String, SharedString, Option<AnyElement>)> =
            vec![(String::new(), "Only profile".into(), None)];
        for profile in listed {
            // The row of the saved profile keeps the saved text, a name or an id.
            let value = if chosen.as_ref() == Some(&profile.id) {
                current.clone()
            } else {
                profile.id.clone()
            };
            let name = if profile.name.is_empty() {
                &profile.id
            } else {
                &profile.name
            };
            options.push((value, name.clone().into(), None));
        }
        if !current.is_empty() && chosen.is_none() {
            let label = if matches!(self.slack.profiles, Some(Ok(_))) {
                format!("{current} (not listed)")
            } else {
                current.clone()
            };
            options.push((current.clone(), label.into(), None));
        }
        let ready = self.profile_ops.is_some() && matches!(self.slack.profiles, Some(Ok(_)));
        let reason = self.slack.profiles.as_ref().and_then(unavailable);
        let listed_count = listed.len();
        let select = self.select(
            "slack-dot-profile",
            "Ardia profile",
            &current,
            options,
            Some(208.),
            cx,
            |this, value, cx| {
                this.slack.dot_profile = value;
                this.slack.dot_saved = None;
                cx.notify();
            },
        );
        let button = new_profile_button("slack-dot-new-profile", ready).when(ready, |d| {
            d.on_click(cx.listener(|this, _, window, cx| this.open_dot_new_profile(window, cx)))
        });
        let created = self.slack.created.as_ref().map(|name| {
            Self::slack_text(
                format!("{name} was created in Ardia. Open Ardia to sign in."),
                true,
            )
        });
        // A second profile made in Ardia itself leaves "Only profile" with nothing to mean.
        let unclear = (current.is_empty() && listed_count > 1).then(|| {
            div()
                .debug_selector(|| "slack-dot-profile-unclear".into())
                .child(Self::slack_text(
                    "Ardia has several profiles, so \"Only profile\" does not work and Dot messages are sent by the bot. Choose the profile signed in to Slack and save.",
                    true,
                ))
        });
        labelled("Ardia profile")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(select)
                    .child(button),
            )
            .children(reason.map(|why| Self::slack_text(why, false)))
            .children(unclear)
            .children(created)
            .into_any_element()
    }

    pub(in crate::settings) fn refresh_slack(&mut self, cx: &mut Context<Self>) {
        self.refresh_dot_profiles(cx);
        self.slack.generation += 1;
        let generation = self.slack.generation;
        let Some(store) = self.slack_store() else {
            return;
        };
        let work = cx.background_executor().spawn(async move { load(&store) });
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

    fn dot_inputs(&mut self, cx: &mut Context<Self>) -> [Entity<Input>; 3] {
        if self.slack.dot_inputs.is_none() {
            let field = |label: &str, placeholder: &str, cx: &mut Context<Self>| {
                let (label, placeholder) = (label.to_owned(), placeholder.to_owned());
                cx.new(|cx| {
                    let mut input = Input::field(label, placeholder, content(0.35), cx);
                    input.set_font_size(13.);
                    input
                })
            };
            let user = field("Dot user id", "U0123ABCD", cx);
            let channel = field("Default channel", "C0123ABCD", cx);
            let instructions = field(
                "Default instructions",
                "Added to every task sent to Dot",
                cx,
            );
            let subscriptions = [&user, &channel, &instructions]
                .into_iter()
                .map(|input| {
                    cx.subscribe(input, |this, _, _: &input::Submitted, cx| this.save_dot(cx))
                })
                .collect();
            self.slack.dot_inputs = Some(DotInputs {
                user,
                channel,
                instructions,
                _subscriptions: subscriptions,
            });
        }
        let inputs = self.slack.dot_inputs.as_ref().expect("made above");
        [
            inputs.user.clone(),
            inputs.channel.clone(),
            inputs.instructions.clone(),
        ]
    }

    fn save_dot(&mut self, cx: &mut Context<Self>) {
        let (Some(store), Some(inputs)) = (self.slack_store(), self.slack.dot_inputs.as_ref())
        else {
            return;
        };
        let text = |input: &Entity<Input>| input.read(cx).content.to_string();
        let mut fields = serde_json::json!({
            "dotUserId": text(&inputs.user),
            "dotChannel": text(&inputs.channel),
            "instructions": text(&inputs.instructions),
        });
        let profile = self.slack.dot_profile.clone();
        if profile != self.slack.dot_profile_saved {
            fields["browserProfile"] = profile.clone().into();
        }
        let ops = self.profile_ops.clone();
        let work = cx.background_executor().spawn(async move {
            let (_, shared) = open(&store)?;
            match ops {
                Some(ops) => slack::actions::configure_with(&shared, &fields, &|| {
                    ops.ardia_profiles().map_err(|why| why.message())
                }),
                None => slack::actions::configure(&shared, &fields),
            }
        });
        self.slack.dot_task = Some(cx.spawn(async move |this, cx| {
            let saved = work.await;
            let _ = this.update(cx, |this, cx| {
                if saved.is_ok() {
                    this.slack.dot_profile_saved = profile;
                }
                this.slack.dot_saved = Some(saved.map(|done| match done["profileNote"].as_str() {
                    Some(note) => format!("Saved. {note}"),
                    None => "Saved.".to_owned(),
                }));
                this.refresh_slack(cx);
            });
        }));
    }

    /// The Dot contact: who Dot is, its channel and the instructions every task carries.
    fn dot_form(&mut self, dot: &DotConfig, cx: &mut Context<Self>) -> AnyElement {
        let [user, channel, instructions] = self.dot_inputs(cx);
        // A profile saved behind the form (pinned when a second one was made) shows, unless the
        // user has picked another and not saved it.
        if self.slack.dot_filled
            && self.slack.dot_profile == self.slack.dot_profile_saved
            && self.slack.dot_profile_saved != dot.browser_profile
        {
            self.slack.dot_profile = dot.browser_profile.clone();
            self.slack.dot_profile_saved = dot.browser_profile.clone();
        }
        if !self.slack.dot_filled {
            self.slack.dot_filled = true;
            self.slack.dot_profile = dot.browser_profile.clone();
            self.slack.dot_profile_saved = dot.browser_profile.clone();
            for (input, value) in [
                (&user, &dot.user_id),
                (&channel, &dot.channel),
                (&instructions, &dot.instructions),
            ] {
                let value = value.clone();
                input.update(cx, |input, cx| input.set_text(value, cx));
            }
        }
        let status = match &self.slack.dot_saved {
            Some(Ok(done)) => Self::slack_text(done.clone(), true),
            Some(Err(error)) => Self::slack_text(error.clone(), true),
            None => Self::slack_text("Enter saves too.", false),
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .py_3()
            .child(Self::slack_text("Dot contact: the owner's ChatGPT agent in Slack that Monos hand coding tasks to, one thread per task.", true))
            .child(labelled("Dot user id").child(field_box("settings-slack-dot-user", &user)))
            .child(labelled("Default channel").child(field_box("settings-slack-dot-channel", &channel)))
            .child(self.dot_profile_row(cx))
            .child(
                labelled("Default instructions")
                    .child(field_box("settings-slack-dot-instructions", &instructions)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        secondary_button("slack-dot-save", "Save Dot contact", false, false)
                            .debug_selector(|| "slack-dot-save".into())
                            .child("Save Dot contact")
                            .on_click(cx.listener(|this, _, _, cx| this.save_dot(cx))),
                    )
                    .child(status),
            )
            .children(
                self.slack
                    .new_profile
                    .as_ref()
                    .map(|(dialog, _)| dialog.clone()),
            )
            .into_any_element()
    }

    fn set_slack_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(store) = self.slack_store() else {
            return;
        };
        let work = cx.background_executor().spawn(async move {
            let (_, shared) = open(&store)?;
            shared.update(|s| s.enabled = on)
        });
        self.slack.task = Some(cx.spawn(async move |this, cx| {
            let saved = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = saved {
                    this.slack.test = Some(Err(error));
                }
                this.refresh_slack(cx);
            });
        }));
    }

    fn test_slack(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.slack_store() else {
            return;
        };
        self.slack.testing = true;
        let work = cx.background_executor().spawn(async move {
            let (vault, shared) = open(&store)?;
            slack::test_connection(&vault, &shared).map(|report| report.line(&identity_line))
        });
        self.slack.test_task = Some(cx.spawn(async move |this, cx| {
            let result = work.await.map_err(|e| slack::redact(&e));
            let _ = this.update(cx, |this, cx| {
                this.slack.testing = false;
                this.slack.test = Some(result);
                this.refresh_slack(cx);
            });
        }));
        cx.notify();
    }

    fn slack_text(text: impl Into<SharedString>, strong: bool) -> AnyElement {
        div()
            .text_size(px(12.))
            .text_color(content(if strong { 0.7 } else { 0.5 }))
            .child(text.into())
            .into_any_element()
    }

    /// The Slack group of the Integrations page.
    pub(in crate::settings) fn slack_group(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = Vec::new();
        let info = match &self.slack.info {
            None => {
                rows.push(self.row(
                    None,
                    true,
                    "Status",
                    None,
                    vec![Self::slack_text("Checking…", false)],
                ));
                return self.slack_card(rows);
            }
            Some(Err(error)) => {
                rows.push(self.row(
                    None,
                    true,
                    "Status",
                    None,
                    vec![Self::slack_text(error.clone(), true)],
                ));
                return self.slack_card(rows);
            }
            Some(Ok(info)) => info.clone(),
        };
        let token = |set: bool| if set { "Set" } else { "Missing" };
        rows.push(self.row(
            None,
            true,
            "Tokens",
            Some(
                format!(
                    "Stored in the Vault as '{BOT_TOKEN_ENTRY}' (xoxb-) and '{APP_TOKEN_ENTRY}' (xapp-, Socket Mode). Add or change them on the Vault page."
                )
                .into(),
            ),
            vec![Self::slack_text(
                format!(
                    "Bot token: {} · App token: {}",
                    token(info.tokens.bot),
                    token(info.tokens.app)
                ),
                info.tokens.bot && info.tokens.app,
            )],
        ));
        let status = slack::socket::current_status().label();
        rows.push(self.row(
            None,
            false,
            "Listen for replies",
            Some(
                format!(
                    "Keeps a Socket Mode connection open while the app runs and delivers replies in watched threads to their session or Mono. Now: {status}."
                )
                .into(),
            ),
            vec![self.toggle("slack-enabled", "Listen for replies", info.enabled, false, cx, |this, on, cx| {
                this.set_slack_enabled(on, cx)
            })],
        ));
        let identity = match (&self.slack.test, &info.identity) {
            (Some(Err(error)), _) => error.clone(),
            (Some(Ok(line)), _) => line.clone(),
            (None, Some(me)) => identity_line(me),
            (None, None) => "Not tested yet".into(),
        };
        let ok = !matches!(self.slack.test, Some(Err(_)));
        let testing = self.slack.testing;
        rows.push(self.row(
            None,
            false,
            "Bot",
            Some("Test connection checks both tokens with Slack.".into()),
            vec![
                Self::slack_text(identity, ok),
                secondary_button("slack-test", "Test connection", false, testing)
                    .debug_selector(|| "slack-test".into())
                    .child(if testing { "Testing…" } else { "Test connection" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.slack.testing {
                            this.test_slack(cx)
                        }
                    }))
                    .into_any_element(),
            ],
        ));
        let mut watches = div().flex().flex_col().gap_1();
        if info.watches.is_empty() {
            watches = watches.child(Self::slack_text(
                "None. slack.send watches the thread it posts to.",
                false,
            ));
        }
        let now = (monocode_core::time::now_ms() / 1000) as i64;
        for watch in info.watches.iter().rev().take(SHOWN_WATCHES) {
            let dm = watch
                .dm_user
                .as_ref()
                .map(|u| format!(" · DM with {u}"))
                .unwrap_or_default();
            watches = watches.child(Self::slack_text(
                format!(
                    "{} · thread {} → {}{dm}{}",
                    watch.channel,
                    watch.thread_ts,
                    watch.owner.label(),
                    if watch.slow(now) {
                        " · slow: waits for Dot's 30-min task"
                    } else {
                        ""
                    }
                ),
                true,
            ));
        }
        let dot = if info.dot.user_id.is_empty() {
            "Not set. Set Dot below.".to_owned()
        } else {
            let or = |v: &str, none: &str| {
                if v.is_empty() {
                    none.to_owned()
                } else {
                    v.to_owned()
                }
            };
            format!(
                "Dot {} · channel {} · Ardia profile {} · user token {}",
                info.dot.user_id,
                or(&info.dot.channel, "not set"),
                or(&info.dot.browser_profile, "the only one"),
                token(info.user_token)
            )
        };
        rows.push(self.row(
            None,
            false,
            "Dot",
            Some("Dot answers only messages its owner types, so a send to Dot is typed in your Slack web session in Ardia. If that fails the bot posts it with [Mono] and Dot answers on its 30-minute task.".into()),
            vec![Self::slack_text(dot, !info.dot.user_id.is_empty())],
        ));
        rows.push(self.dot_form(&info.dot, cx));
        let pending = if info.pending == 0 {
            String::new()
        } else {
            format!(" {} message(s) wait for delivery.", info.pending)
        };
        rows.push(self.row(
            None,
            false,
            "Active watches",
            Some(format!("{} thread(s).{pending}", info.watches.len()).into()),
            vec![watches.into_any_element()],
        ));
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
