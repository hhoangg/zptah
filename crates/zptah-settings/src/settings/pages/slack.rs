//! Settings > Integrations > Slack: whether the two tokens are in the vault (never their values),
//! the listener switch and state, Test connection with the bot identity, and the watched threads.
//! Every read and the test run on the background executor.
use crate::{
    runtime::{Database, locked},
    settings::{SettingsView, widgets::secondary_button},
    theme::*,
};
use gpui::{AnyElement, Context, SharedString, Task, div, prelude::*, px};
use monocode_core::{
    mono::vault::Vault,
    slack::{
        self, APP_TOKEN_ENTRY, BOT_TOKEN_ENTRY, TokenStatus,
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

    pub(in crate::settings) fn refresh_slack(&mut self, cx: &mut Context<Self>) {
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
            slack::test_connection(&vault, &shared).map(|me| identity_line(&me))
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
            (Some(Ok(line)), _) => format!("Connected as {line}"),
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
            "Not set. A Mono sets it on your request with slack.config.".to_owned()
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
