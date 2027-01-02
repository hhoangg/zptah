//! Settings > Integrations > Slack > a Dot: the guided setup. Six rows that check themselves, save
//! at once and say what is wrong and how to fix it. Leaving and coming back continues, because every
//! row shows what is saved and what its check finds.
//!
//! Nothing here runs without the owner's click, and the work runs off the UI thread. Pasted tokens
//! go straight to the vault (the configuration token nowhere); their fields are emptied at once.
use super::slack::{read_info, slack_text};
use crate::{
    ardia_profiles::{NewProfileDialog, NewProfileEvent, new_profile_button, unavailable},
    cloud_dialog_ui::{field_box, labelled, text_box},
    input::{self, Input},
    popover::Align,
    settings::{SettingsView, widgets::secondary_button},
    theme::*,
};
use gpui::{
    AnyElement, Context, Entity, Image, ImageFormat, SharedString, Subscription, Task, Window, div,
    img, prelude::*, px,
};
use monocode_core::{
    git_credentials::Secret,
    slack::{
        self, APP_TOKEN_ENTRY, BOT_TOKEN_ENTRY,
        actions::{Context as Slack, MAX_CHANNELS},
        browser_send::pick_profile,
        config,
        dots::{Dot, RouteChoice},
        oauth::{self, Allow, NewApp},
        setup::{self, Asked, Checks, Found, People, Step, Tick},
    },
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// A text field saves itself this long after the last key.
const SAVE_AFTER: Duration = Duration::from_millis(700);
/// The best matches come first; the rest of a large workspace shows names only.
const MAX_PICTURES: usize = 24;

/// How often, and how many times, a missing member of the channel is looked for.
const INVITE_PAUSE: Duration = Duration::from_secs(5);
const INVITE_LOOKS: usize = 60;

/// The open Dot's page.
pub(in crate::settings) struct DotPage {
    pub id: String,
    pub checks: Option<Checks>,
    checking: Option<Task<()>>,
    checking_browser: Option<Task<()>>,
    /// What the owner just chose and is being saved, by save: shown at once, gone when the save
    /// returns, with or without success.
    saving: Vec<(u64, Value)>,
    people: Option<Result<People, String>>,
    /// The bots' pictures, by address.
    pictures: HashMap<String, Arc<Image>>,
    picturing: Option<Task<()>>,
    /// Another Dot was just chosen: the test is the next thing to do.
    test_next: bool,
    /// Asks Slack again whether the channel has everyone, while the owner invites by hand.
    inviting: Option<Task<()>>,
    channels: Option<Result<Vec<(String, String)>, String>>,
    /// The step something runs for, and what.
    busy: Option<(Step, SharedString)>,
    /// What the last click of a step answered.
    said: Option<(Step, Result<String, String>)>,
    work: Option<Task<()>>,
    /// The app just made, until its Allow worked. It holds the client secret, in memory only.
    app: Option<Arc<NewApp>>,
    stop: Arc<AtomicBool>,
    by_hand: bool,
    paste_bot: bool,
    asked: Option<Asked>,
    /// Dot's own words wait in the Plugins field until the owner keeps them.
    plugins_unread: bool,
    removing: bool,
    fields: Fields,
    /// A text field saves itself a moment after the last key.
    typing: Option<Task<()>>,
    /// That moment is not over yet.
    unsaved: bool,
    /// Why the last change was not saved, and of which field: it is shown there.
    refused: Option<(&'static str, String)>,
    new_profile: Option<(Entity<NewProfileDialog>, Subscription)>,
    created: Option<String>,
}

impl Drop for DotPage {
    fn drop(&mut self) {
        // A wait for Allow ends with the page.
        self.stop.store(true, Ordering::SeqCst);
    }
}

struct Fields {
    config_token: Entity<Input>,
    app_token: Entity<Input>,
    bot_token: Entity<Input>,
    name: Entity<Input>,
    instructions: Entity<Input>,
    plugins: Entity<Input>,
    _subscriptions: Vec<Subscription>,
}

/// Which pasted token.
#[derive(Clone, Copy)]
enum Pasted {
    App,
    Bot,
}

impl Fields {
    fn new(dot: &Dot, cx: &mut Context<SettingsView>) -> Self {
        let make = |label: &str, hint: &str, text: &str, secret: bool, cx: &mut Context<_>| {
            let (label, hint, text) = (label.to_owned(), hint.to_owned(), text.to_owned());
            cx.new(|cx| {
                let mut input = Input::field(label, hint, content(0.35), cx);
                input.set_font_size(13.);
                input.set_secret(secret);
                if !text.is_empty() {
                    input.set_text(text, cx);
                }
                input
            })
        };
        let config_token = make("Configuration token", "xoxe.xoxp-…", "", true, cx);
        let app_token = make("App-level token", "xapp-…", "", true, cx);
        let bot_token = make("Bot token", "xoxb-…", "", true, cx);
        let name = make("Name", "Dot", &dot.name, false, cx);
        let long = |label: &str, hint: &str, text: &str, cx: &mut Context<_>| {
            cx.new(|cx| {
                let mut input = Input::growing_field(label, hint, cx);
                input.set_text_from_start(text.to_owned(), cx);
                input
            })
        };
        let instructions = long(
            "Instructions",
            "Put in front of every task, for example: work in a branch and open a PR",
            &dot.instructions,
            cx,
        );
        let plugins = long("Plugins", "For example: GitHub, Figma", &dot.plugins, cx);
        let mut subscriptions = vec![
            cx.subscribe(&config_token, |this, _, _: &input::Submitted, cx| {
                this.create_slack_app(cx)
            }),
            cx.subscribe(&app_token, |this, _, _: &input::Submitted, cx| {
                this.paste_token(Pasted::App, cx)
            }),
            cx.subscribe(&bot_token, |this, _, _: &input::Submitted, cx| {
                this.paste_token(Pasted::Bot, cx)
            }),
        ];
        for field in [&name, &instructions, &plugins] {
            subscriptions.push(cx.subscribe(field, |this, _, _: &input::Changed, cx| {
                this.save_texts_soon(cx)
            }));
        }
        for field in [&name, &instructions] {
            subscriptions.push(cx.subscribe(field, |this, _, _: &input::Submitted, cx| {
                this.save_texts(cx)
            }));
        }
        // Only here: what Dot wrote is kept when the owner says so at the list itself.
        subscriptions.push(cx.subscribe(&plugins, |this, _, _: &input::Submitted, cx| {
            this.keep_plugins(cx)
        }));
        Self {
            config_token,
            app_token,
            bot_token,
            name,
            instructions,
            plugins,
            _subscriptions: subscriptions,
        }
    }
}

/// Takes what a token field holds and empties it.
fn take(field: &Entity<Input>, cx: &mut Context<SettingsView>) -> Option<Secret> {
    field.update(cx, |field, cx| {
        let value = Secret::new(field.content.trim().to_owned());
        field.set_text(String::new(), cx);
        (!value.as_str().is_empty()).then_some(value)
    })
}

/// Puts the chosen `fields` into the shown Dot. What they mean in full is the save's to decide.
fn choose(dot: &mut Dot, fields: &Value) {
    for (key, to) in [
        ("browserProfile", &mut dot.browser_profile),
        ("dotUserId", &mut dot.user_id),
        ("handle", &mut dot.handle),
        ("ownerUserId", &mut dot.owner_user_id),
        ("dotChannel", &mut dot.channel),
        ("name", &mut dot.name),
        ("instructions", &mut dot.instructions),
        ("plugins", &mut dot.plugins),
    ] {
        if let Some(value) = fields[key].as_str() {
            *to = value.to_owned();
        }
    }
    if let Some(route) = fields["route"].as_str().and_then(RouteChoice::from_key) {
        dot.route = route;
    }
}

/// The field a save is about: what was chosen, not what goes with it.
fn field_of(fields: &Value) -> &'static str {
    [
        "browserProfile",
        "dotUserId",
        "ownerUserId",
        "dotChannel",
        "route",
        "name",
        "instructions",
    ]
    .into_iter()
    .find(|key| fields.get(key).is_some())
    .unwrap_or("plugins")
}

/// The row of a field, for one that is chosen in a row.
fn step_of(field: &str) -> Option<Step> {
    match field {
        "browserProfile" => Some(Step::Browser),
        "dotUserId" | "ownerUserId" => Some(Step::Dot),
        "dotChannel" => Some(Step::Channel),
        _ => None,
    }
}

/// Which rows a saved change can turn: the one that asks Ardia, and those that ask Slack.
fn rows_of(fields: &Value) -> (bool, bool) {
    let any = |keys: &[&str]| keys.iter().any(|key| fields.get(key).is_some());
    (
        any(&["browserProfile"]),
        any(&["dotUserId", "ownerUserId", "dotChannel"]),
    )
}

impl SettingsView {
    /// The open Dot as it is saved.
    fn saved_dot(&self) -> Option<Dot> {
        let page = self.slack.page.as_ref()?;
        let info = self.slack.info.as_ref()?.as_ref().ok()?;
        info.dots.iter().find(|d| d.id == page.id).cloned()
    }

    /// The open Dot as it is shown: with the choices that are still being saved.
    fn page_dot(&self) -> Option<Dot> {
        let mut dot = self.saved_dot()?;
        for (_, fields) in &self.slack.page.as_ref()?.saving {
            choose(&mut dot, fields);
        }
        Some(dot)
    }

    fn slack_context(&self) -> Option<impl FnOnce() -> Result<Slack, String> + Send + use<>> {
        let store = self.slack_store()?;
        Some(move || Slack::for_store(&*crate::runtime::locked(&store)?))
    }

    /// Closes the open Dot. What was just typed is saved first.
    pub(super) fn leave_dot(&mut self, cx: &mut Context<Self>) {
        if self.slack.page.as_ref().is_some_and(|p| p.unsaved) {
            self.save_texts(cx);
        }
        self.slack.page = None;
    }

    /// Saves what was just typed when the page goes away without [`Self::leave_dot`]: Settings is
    /// closed (`after_others`: once the saves before it are done), or the app quits.
    pub(in crate::settings) fn save_typed_texts(
        &mut self,
        after_others: bool,
        cx: &gpui::App,
    ) -> Option<Task<()>> {
        let page = self.slack.page.as_mut().filter(|p| p.unsaved)?;
        page.unsaved = false;
        let id = page.id.clone();
        let mut fields = self.changed_texts(cx)?;
        fields["dot"] = json!(id);
        let context = self.slack_context()?;
        let before = self.slack.last_save.take().filter(|_| after_others);
        Some(cx.background_executor().spawn(async move {
            if let Some(before) = before {
                let _ = before.recv().await;
            }
            let saved = context().and_then(|ctx| config::configure(&ctx.shared, &fields));
            if let Err(error) = saved {
                log::warn!("slack: {}", slack::redact(&error));
            }
        }))
    }

    pub(super) fn open_dot(&mut self, dot: &Dot, cx: &mut Context<Self>) {
        self.leave_dot(cx);
        self.slack.page = Some(DotPage {
            id: dot.id.clone(),
            checks: None,
            checking: None,
            checking_browser: None,
            saving: Vec::new(),
            people: None,
            pictures: HashMap::new(),
            picturing: None,
            test_next: false,
            inviting: None,
            channels: None,
            busy: None,
            said: None,
            work: None,
            app: None,
            stop: Arc::default(),
            by_hand: false,
            paste_bot: false,
            asked: None,
            plugins_unread: false,
            removing: false,
            fields: Fields::new(dot, cx),
            typing: None,
            unsaved: false,
            refused: None,
            new_profile: None,
            created: None,
        });
        self.check_dot(cx);
        cx.notify();
    }

    /// Checks every row, and reads the members and channels they choose from.
    pub(super) fn check_dot(&mut self, cx: &mut Context<Self>) {
        self.check_dot_browser(cx);
        self.check_dot_slack(cx);
    }

    /// Takes in what a check of some rows found. The Dot's status line follows once all are known.
    fn note_rows(&mut self, found: Checks) {
        let Some(page) = self.slack.page.as_mut() else {
            return;
        };
        let checks = page.checks.get_or_insert_default();
        checks.retain(|(step, _)| !found.iter().any(|(new, _)| new == step));
        checks.extend(found);
        let knows = |step: Step| checks.iter().any(|(s, _)| *s == step);
        if knows(Step::Browser) && knows(Step::Channel) {
            // In the order of the page: the status line tells the first thing that is wrong.
            checks.sort_by_key(|(step, _)| *step as u8);
            let (id, checks) = (page.id.clone(), checks.clone());
            self.note_checks(id, checks);
        }
    }

    /// Checks the first row, the only one that asks Ardia.
    fn check_dot_browser(&mut self, cx: &mut Context<Self>) {
        let (Some(context), Some(page)) = (self.slack_context(), self.slack.page.as_mut()) else {
            return;
        };
        let id = page.id.clone();
        let ops = self.profile_ops.clone();
        let work = cx.background_executor().spawn(async move {
            let dot = context()?.shared.snapshot().dot_by_id(&id).cloned();
            let found = setup::check_browser(dot.as_ref(), &|| match &ops {
                Some(ops) => ops.ardia_profiles().map_err(|why| why.message()),
                None => slack::browser_send::profiles(),
            });
            Ok::<_, String>((id, found))
        });
        page.checking_browser = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                if let (Ok((id, found)), Some(page)) = (found, this.slack.page.as_ref())
                    && page.id == id
                {
                    this.note_rows(vec![(Step::Browser, found)]);
                }
                cx.notify();
            });
        }));
    }

    /// Checks the rows that ask Slack.
    fn check_dot_slack(&mut self, cx: &mut Context<Self>) {
        let (Some(context), Some(page)) = (self.slack_context(), self.slack.page.as_mut()) else {
            return;
        };
        let id = page.id.clone();
        let work = cx.background_executor().spawn(async move {
            let ctx = context()?;
            let dot = ctx.shared.snapshot().dot_by_id(&id).cloned();
            let checks = setup::check_slack(&ctx, dot.as_ref());
            let connected = checks.iter().any(|(s, f)| *s == Step::Allow && f.done());
            let lists = connected.then(|| {
                let owner = setup::known_owner(&ctx);
                (setup::people(&ctx, &owner), setup::channels(&ctx))
            });
            let inviting = setup::waits_for_invite(dot.as_ref(), &checks);
            Ok::<_, String>((id, checks, lists, inviting))
        });
        page.checking = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                if let (Ok((id, checks, lists, inviting)), Some(page)) =
                    (found, this.slack.page.as_mut())
                    && page.id == id
                {
                    page.checking = None;
                    if let Some((people, channels)) = lists {
                        page.people = Some(people.map_err(|e| slack::redact(&e)));
                        page.channels = Some(channels.map_err(|e| slack::redact(&e)));
                    }
                    let named = match &page.channels {
                        Some(Ok(list)) => list.clone(),
                        _ => Vec::new(),
                    };
                    this.note_channels(&named);
                    this.note_rows(checks);
                    this.load_pictures(cx);
                    this.watch_invite(inviting, cx);
                }
                this.refresh_slack_info(cx);
            });
        }));
    }

    /// While someone is missing in the channel, looks every few seconds whether the owner invited
    /// them in Slack. It ends with the page, or after some minutes.
    fn watch_invite(&mut self, waits: bool, cx: &mut Context<Self>) {
        let Some(page) = self.slack.page.as_mut() else {
            return;
        };
        if !waits {
            page.inviting = None;
            return;
        }
        if page.inviting.is_some() {
            return;
        }
        let id = page.id.clone();
        page.inviting = Some(cx.spawn(async move |this, cx| {
            let mut ready = false;
            for _ in 0..INVITE_LOOKS {
                cx.background_executor().timer(INVITE_PAUSE).await;
                let Ok(Some(context)) = this.update(cx, |this, _| this.slack_context()) else {
                    return;
                };
                let id = id.clone();
                let look = cx.background_executor().spawn(async move {
                    context().is_ok_and(|ctx| setup::channel_ready(&ctx, &id))
                });
                ready = look.await;
                if ready {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                let Some(page) = this.slack.page.as_mut().filter(|p| p.id == id) else {
                    return;
                };
                if ready {
                    if matches!(page.said, Some((Step::Channel, _))) {
                        page.said = None;
                    }
                    this.check_dot(cx);
                }
                // Last: it drops this task.
                if let Some(page) = this.slack.page.as_mut() {
                    page.inviting = None;
                }
            });
        }));
    }

    /// Fetches the pictures of the first bots that have none yet. One that fails is left out.
    fn load_pictures(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.slack.page.as_mut() else {
            return;
        };
        let Some(Ok(people)) = &page.people else {
            return;
        };
        let wanted: Vec<String> = people
            .bots
            .iter()
            .take(MAX_PICTURES)
            .filter_map(|m| m.picture.clone())
            .filter(|url| !page.pictures.contains_key(url))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let (send, found) = async_channel::unbounded();
        let _ = std::thread::Builder::new()
            .name("slack-pictures".into())
            .spawn(move || {
                for url in wanted {
                    let Ok(bytes) = monocode_core::inbox::avatar_png_here(&url) else {
                        continue;
                    };
                    // The page was closed.
                    if send.send_blocking((url, bytes)).is_err() {
                        return;
                    }
                }
            });
        page.picturing = Some(cx.spawn(async move |this, cx| {
            while let Ok((url, bytes)) = found.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(page) = this.slack.page.as_mut() {
                        let image = Image::from_bytes(ImageFormat::Png, bytes);
                        page.pictures.insert(url, Arc::new(image));
                        cx.notify();
                    }
                });
            }
        }));
    }

    /// Runs one step's work on a thread of its own (it waits for Slack, Ardia or the owner) and
    /// shows what it answers. `then` runs when it worked.
    fn step_work<T: Send + 'static>(
        &mut self,
        step: Step,
        label: &'static str,
        work: impl FnOnce(Slack) -> Result<T, String> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) -> Option<String> + 'static,
        cx: &mut Context<Self>,
    ) {
        let (Some(context), Some(page)) = (self.slack_context(), self.slack.page.as_mut()) else {
            return;
        };
        if page.busy.is_some() {
            return;
        }
        page.busy = Some((step, label.into()));
        page.said = None;
        let id = page.id.clone();
        let (done, result) = async_channel::bounded(1);
        let started = std::thread::Builder::new()
            .name("slack-setup".into())
            .spawn(move || {
                let _ = done.send_blocking(context().and_then(work));
            });
        if started.is_err() {
            page.busy = None;
            return;
        }
        page.work = Some(cx.spawn(async move |this, cx| {
            let result = result.recv().await;
            let _ = this.update(cx, |this, cx| {
                let Some(page) = this.slack.page.as_mut().filter(|p| p.id == id) else {
                    return;
                };
                page.busy = None;
                let said = match result {
                    Ok(Ok(value)) => then(this, value, cx).map(Ok),
                    Ok(Err(error)) => Some(Err(slack::redact(&error))),
                    Err(_) => Some(Err("It stopped before it answered.".into())),
                };
                if let Some(page) = this.slack.page.as_mut() {
                    page.said = said.map(|said| (step, said));
                }
                // What it saved shows now, not after the check.
                this.refresh_slack_info(cx);
                if step == Step::Browser {
                    this.check_dot_browser(cx);
                } else {
                    this.check_dot_slack(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Saves fields of the open Dot. `invite`: its channel or user changed, so its members are
    /// invited.
    fn save_dot(&mut self, fields: Value, invite: bool, cx: &mut Context<Self>) {
        self.save_dot_as(fields, invite, false, cx)
    }

    /// `replaced`: this save makes the Dot another one, which is to be tested next.
    ///
    /// The page shows the choice at once. When the save returns, the page shows what is saved then:
    /// the choice, or the value from before with why it was refused. Checks come after that.
    fn save_dot_as(
        &mut self,
        mut fields: Value,
        invite: bool,
        replaced: bool,
        cx: &mut Context<Self>,
    ) {
        let (Some(context), Some(store)) = (self.slack_context(), self.slack_store()) else {
            return;
        };
        let before = self.slack.last_save.take();
        self.slack.saves += 1;
        let save = self.slack.saves;
        let Some(page) = self.slack.page.as_mut() else {
            self.slack.last_save = before;
            return;
        };
        let id = page.id.clone();
        page.saving.push((save, fields.clone()));
        let (ardia, asks_slack) = rows_of(&fields);
        let field = field_of(&fields);
        fields["dot"] = json!(id);
        let ops = self.profile_ops.clone();
        let (saved_now, after) = async_channel::bounded::<()>(1);
        self.slack.last_save = Some(after);
        // Not kept in the page: a second change never cancels the first one's save.
        cx.spawn(async move |this, cx| {
            // One after the other, so the last choice is the one that stays.
            if let Some(before) = before {
                let _ = before.recv().await;
            }
            let wanted = id.clone();
            let work = cx.background_executor().spawn(async move {
                let saved = context().and_then(|ctx| {
                    let saved = match ops {
                        Some(ops) => config::configure_with(&ctx.shared, &fields, &|| {
                            ops.ardia_profiles().map_err(|why| why.message())
                        }),
                        None => config::configure(&ctx.shared, &fields),
                    }?;
                    let dot = ctx.shared.snapshot().dot_by_id(&wanted).cloned();
                    let note = saved["profileNote"].as_str().map(str::to_owned);
                    Ok((note, dot.filter(|d| invite && d.usable()), ctx))
                });
                (saved, read_info(&store))
            });
            let (saved, info) = work.await;
            drop(saved_now);
            let invites = this.update(cx, |this, cx| {
                this.show_slack_info(info, cx);
                // Another Dot may be open by now.
                let Some(page) = this.slack.page.as_mut().filter(|p| p.id == id) else {
                    if let Err(error) = &saved {
                        this.slack.error = Some(slack::redact(error));
                    }
                    return None;
                };
                page.saving.retain(|(n, _)| *n != save);
                let (note, dot, ctx) = match saved {
                    Ok(saved) => saved,
                    Err(error) => {
                        page.refused = Some((field, slack::redact(&error)));
                        return None;
                    }
                };
                if replaced {
                    page.test_next = true;
                    page.asked = None;
                }
                page.refused = None;
                if let Some(note) = note {
                    page.said = Some((Step::Browser, Err(note)));
                }
                if ardia {
                    this.check_dot_browser(cx);
                }
                match dot {
                    Some(dot) => Some((ctx, dot)),
                    None => {
                        if asks_slack {
                            this.check_dot_slack(cx);
                        }
                        None
                    }
                }
            });
            let Ok(Some((ctx, dot))) = invites else {
                return;
            };
            // The change is saved: an invite that failed is something to do by hand.
            let invited = cx.background_executor().spawn(async move {
                setup::invite(&ctx, &dot).unwrap_or_else(|error| Some(slack::redact(&error)))
            });
            let by_hand = invited.await;
            let _ = this.update(cx, |this, cx| {
                let Some(page) = this.slack.page.as_mut().filter(|p| p.id == id) else {
                    return;
                };
                if let Some(by_hand) = by_hand {
                    page.said = Some((Step::Channel, Err(by_hand)));
                }
                this.check_dot_slack(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save_texts_soon(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.slack.page.as_mut() else {
            return;
        };
        page.unsaved = true;
        page.typing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = this.update(cx, |this, cx| this.save_texts(cx));
        }));
    }

    /// Saves the text fields that differ from what is saved. Plugins Dot itself wrote are left out
    /// until the owner keeps them: nothing from Slack reaches a Mono's rules unread.
    fn save_texts(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.slack.page.as_mut() {
            page.unsaved = false;
        }
        if let Some(fields) = self.changed_texts(cx) {
            self.save_dot(fields, false, cx);
        }
    }

    fn changed_texts(&self, cx: &gpui::App) -> Option<Value> {
        let (dot, page) = (self.page_dot()?, self.slack.page.as_ref()?);
        let text = |field: &Entity<Input>| field.read(cx).content.trim().to_owned();
        let mut fields = json!({});
        let name = text(&page.fields.name);
        if !name.is_empty() && name != dot.name {
            fields["name"] = json!(name);
        }
        let instructions = text(&page.fields.instructions);
        if instructions != dot.instructions {
            fields["instructions"] = json!(instructions);
        }
        let plugins = text(&page.fields.plugins);
        if !page.plugins_unread && plugins != dot.plugins {
            fields["plugins"] = json!(plugins);
        }
        (fields != json!({})).then_some(fields)
    }

    fn keep_plugins(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.slack.page.as_mut() {
            page.plugins_unread = false;
        }
        self.save_texts(cx);
    }

    fn create_slack_app(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self
            .slack
            .page
            .as_ref()
            .map(|p| p.fields.config_token.clone())
        else {
            return;
        };
        let Some(token) = take(&field, cx) else {
            return;
        };
        self.step_work(
            Step::App,
            "Creating the app…",
            move |ctx| oauth::create_app(&ctx.vault, &ctx.shared, token, ctx.base.as_deref()),
            |this, app, _| {
                if let Some(page) = this.slack.page.as_mut() {
                    page.app = Some(Arc::new(app));
                }
                Some("The app was created. Now allow it in your workspace.".into())
            },
            cx,
        );
    }

    fn paste_token(&mut self, which: Pasted, cx: &mut Context<Self>) {
        let Some(page) = self.slack.page.as_ref() else {
            return;
        };
        let (field, step, entry, prefix) = match which {
            Pasted::App => (&page.fields.app_token, Step::App, APP_TOKEN_ENTRY, "xapp-"),
            Pasted::Bot => (
                &page.fields.bot_token,
                Step::Allow,
                BOT_TOKEN_ENTRY,
                "xoxb-",
            ),
        };
        let app = page.app.clone().filter(|_| matches!(which, Pasted::Bot));
        let Some(token) = take(&field.clone(), cx) else {
            return;
        };
        self.step_work(
            step,
            "Saving…",
            move |ctx| {
                oauth::save_token(&ctx.vault, entry, prefix, token)?;
                if let Some(app) = &app {
                    app.save_app_token(&ctx.vault, &ctx.shared)?;
                }
                // Another app's bot is not known yet.
                ctx.shared.update(|s| s.identity = None)
            },
            |_, (), _| Some("Saved in the Vault.".into()),
            cx,
        );
    }

    fn allow_slack_app(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.slack.page.as_mut().filter(|p| p.busy.is_none()) else {
            return;
        };
        let Some(app) = page.app.clone() else {
            return;
        };
        page.stop = Arc::default();
        let stop = page.stop.clone();
        let allow = match Allow::start(&app) {
            Ok(allow) => allow,
            Err(error) => {
                page.said = Some((Step::Allow, Err(error)));
                cx.notify();
                return;
            }
        };
        cx.open_url(&allow.url);
        self.step_work(
            Step::Allow,
            "Waiting for you to click Allow in your browser…",
            move |ctx| allow.finish(&app, &ctx.vault, &ctx.shared, &stop, ctx.base.as_deref()),
            |this, (), _| {
                // The client secret is not needed again.
                if let Some(page) = this.slack.page.as_mut() {
                    page.app = None;
                }
                None
            },
            cx,
        );
    }

    fn check_sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(dot) = self.page_dot() else {
            return;
        };
        // Until it answers, and when it fails, the row has no green check.
        self.note_sign_in(&dot.id, &dot.browser_profile, false, cx);
        let (id, profile) = (dot.id, dot.browser_profile);
        let checked = profile.clone();
        self.step_work(
            Step::Browser,
            "Opening Slack in Ardia…",
            move |ctx| setup::check_sign_in(&ctx, &checked),
            move |this, _, cx| {
                this.note_sign_in(&id, &profile, true, cx);
                None
            },
            cx,
        );
    }

    fn choose_dot(&mut self, user: String, cx: &mut Context<Self>) {
        let (Some(dot), Some(page)) = (self.page_dot(), self.slack.page.as_mut()) else {
            return;
        };
        let Some(Ok(people)) = &page.people else {
            return;
        };
        let Some(member) = people.find(&user).cloned() else {
            return;
        };
        if people.has_twin(&user) {
            page.refused = Some((
                "dotUserId",
                format!(
                    "Two bots are called @{} in your workspace, so a mention could reach the wrong one. Rename one of them in ChatGPT, then choose again.",
                    member.name
                ),
            ));
            cx.notify();
            return;
        }
        let replaced = !dot.user_id.is_empty() && dot.user_id != user;
        let mut fields = json!({"dotUserId": user, "handle": member.name});
        // Who clicked Allow is the owner, unless a user token says so already.
        let state = self.slack.info.as_ref().and_then(|i| i.as_ref().ok());
        if let Some(info) = state
            && dot.owner_user_id.is_empty()
            && !info.owner_known
            && !info.installer.is_empty()
        {
            fields["ownerUserId"] = json!(info.installer);
        }
        self.save_dot_as(fields, true, replaced, cx);
    }

    fn make_dot_channel(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.slack.page.as_ref().map(|p| p.id.clone()) else {
            return;
        };
        self.step_work(
            Step::Channel,
            "Creating the channel…",
            move |ctx| {
                let channel = setup::create_channel(&ctx)?;
                config::configure(&ctx.shared, &json!({"dot": id, "dotChannel": channel}))?;
                match ctx.shared.snapshot().dot_by_id(&id) {
                    Some(dot) => setup::invite(&ctx, dot),
                    None => Ok(None),
                }
            },
            |_, by_hand, _| by_hand,
            cx,
        );
    }

    /// Asks the open Dot one question and shows each tick as it comes.
    fn ask_dot(&mut self, question: &'static str, for_plugins: bool, cx: &mut Context<Self>) {
        let Some(dot) = self.saved_dot() else {
            return;
        };
        let (ticks, seen) = async_channel::unbounded::<Asked>();
        let id = dot.id.clone();
        if let Some(page) = self.slack.page.as_mut().filter(|p| p.busy.is_none()) {
            page.asked = Some(Asked::default());
        } else {
            return;
        }
        cx.spawn(async move |this, cx| {
            while let Ok(asked) = seen.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(page) = this.slack.page.as_mut().filter(|p| p.id == id) {
                        page.asked = Some(asked);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        self.step_work(
            Step::Test,
            "Asking your Dot…",
            move |ctx| {
                setup::ask(&ctx, &dot, question, &|asked| {
                    let _ = ticks.try_send(asked.clone());
                })
            },
            move |this, asked, cx| {
                let page = this.slack.page.as_mut()?;
                let answer = asked.answer.clone();
                page.asked = Some(asked);
                let answer = answer?;
                if !for_plugins {
                    return None;
                }
                let short: String = answer
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(config::MAX_INSTRUCTIONS)
                    .collect();
                page.plugins_unread = true;
                let field = page.fields.plugins.clone();
                field.update(cx, |field, cx| field.set_text_from_start(short, cx));
                Some("Your Dot answered. Read its list in Plugins, then keep it.".into())
            },
            cx,
        );
    }

    fn remove_dot(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.slack.page.as_mut() else {
            return;
        };
        if !page.removing {
            page.removing = true;
            cx.notify();
            return;
        }
        let id = page.id.clone();
        self.slack.page = None;
        self.change_slack(move |s| s.remove_dot(&id), cx);
    }

    /// The Name field of the open "New Ardia profile" dialog (tests type into it).
    #[cfg(any(test, feature = "test-support"))]
    pub fn dot_new_profile_name(&self, cx: &gpui::App) -> Option<Entity<Input>> {
        let (dialog, _) = self.slack.page.as_ref()?.new_profile.as_ref()?;
        Some(dialog.read(cx).name_field())
    }

    /// The text fields of the open page: name, instructions, plugins (tests type into them).
    #[cfg(any(test, feature = "test-support"))]
    pub fn dot_text_fields(&self) -> Option<[Entity<Input>; 3]> {
        let fields = &self.slack.page.as_ref()?.fields;
        Some([
            fields.name.clone(),
            fields.instructions.clone(),
            fields.plugins.clone(),
        ])
    }

    /// Saves `fields` of the open Dot, as a choice in one of its lists does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn choose_for_dot(&mut self, fields: Value, cx: &mut Context<Self>) {
        self.save_dot(fields, false, cx);
    }

    /// The open Dot as the page shows it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn shown_dot(&self) -> Option<Dot> {
        self.page_dot()
    }

    /// Chooses another Slack user for the open Dot, as a click in the list of `people` does.
    pub fn choose_dot_from(&mut self, people: People, user: &str, cx: &mut Context<Self>) {
        if let Some(page) = self.slack.page.as_mut() {
            page.people = Some(Ok(people));
        }
        self.choose_dot(user.to_owned(), cx);
    }

    /// Opens the shared dialog. A new profile is never selected for a Dot by itself.
    fn open_dot_new_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ops), true) = (self.profile_ops.clone(), self.slack.page.is_some()) else {
            return;
        };
        let dialog = cx.new(|cx| NewProfileDialog::new(ops, window, cx));
        let events = cx.subscribe(&dialog, |this, _, event: &NewProfileEvent, cx| {
            if let Some(page) = this.slack.page.as_mut() {
                match event {
                    NewProfileEvent::Created(made) => {
                        page.created = Some(made.name.clone());
                        page.new_profile = None;
                    }
                    NewProfileEvent::Failed => (),
                    NewProfileEvent::Closed => page.new_profile = None,
                }
            }
            if !matches!(event, NewProfileEvent::Closed) {
                this.refresh_dot_profiles(cx);
                // A Dot's profile may just have been pinned.
                this.refresh_slack_info(cx);
            }
            cx.notify();
        });
        if let Some(page) = self.slack.page.as_mut() {
            page.created = None;
            page.new_profile = Some((dialog, events));
        }
        cx.notify();
    }

    fn slack_button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let busy = self.slack.page.as_ref().is_some_and(|p| p.busy.is_some());
        let label = label.into();
        secondary_button(id, label.clone(), false, busy)
            .debug_selector(move || id.into())
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                if !busy {
                    click(this, cx)
                }
            }))
            .into_any_element()
    }

    fn slack_link(
        &self,
        id: &'static str,
        label: &'static str,
        url: impl Fn() -> String + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.slack_button(id, label, cx, move |_, cx| cx.open_url(&url()))
    }

    /// One numbered row: its mark, title, what the check found, what the last click said, controls.
    fn step_row(
        &self,
        number: usize,
        step: Step,
        title: &'static str,
        controls: Vec<AnyElement>,
    ) -> AnyElement {
        let page = self.slack.page.as_ref();
        let found = page
            .and_then(|p| p.checks.as_ref())
            .and_then(|checks| checks.iter().find(|(s, _)| *s == step))
            .map(|(_, found)| found);
        let signed_in =
            step == Step::Browser && self.page_dot().is_some_and(|dot| self.signed_in(&dot));
        let (mark, color, line) = match found {
            Some(Found::Unproven(_)) if signed_in => {
                ("✓", green(), "Signed in to Slack.".to_owned())
            }
            Some(Found::Unproven(text)) => ("·", content(0.4), text.clone()),
            Some(Found::Done(text)) => ("✓", green(), text.clone()),
            Some(Found::Wrong(text)) => ("!", amber(), text.clone()),
            Some(Found::Waiting(text)) => ("·", content(0.4), text.clone()),
            None if step == Step::Test => ("·", content(0.4), String::new()),
            None => ("·", content(0.4), "Checking…".to_owned()),
        };
        let busy = page
            .and_then(|p| p.busy.as_ref())
            .filter(|(s, _)| *s == step)
            .map(|(_, label)| slack_text(label.clone(), true));
        let said = page
            .and_then(|p| p.said.as_ref())
            .filter(|(s, _)| *s == step)
            .map(|(_, said)| match said {
                Ok(text) => slack_text(text.clone(), true),
                Err(text) => div()
                    .text_size(px(12.))
                    .text_color(amber())
                    .child(text.clone())
                    .into_any_element(),
            });
        let refused = page
            .and_then(|p| p.refused.as_ref())
            .filter(|(field, _)| step_of(field) == Some(step))
            .map(|(_, why)| refusal(why));
        div()
            .id(("slack-step", number))
            .debug_selector(move || format!("slack-step-{number}"))
            .flex()
            .gap_3()
            .py_2()
            .child(
                div()
                    .debug_selector(move || {
                        let state = match mark {
                            "✓" => "done",
                            "!" => "wrong",
                            _ => "open",
                        };
                        format!("slack-step-{number}-{state}")
                    })
                    .w(px(16.))
                    .flex_shrink_0()
                    .text_size(px(13.))
                    .text_color(color)
                    .child(mark),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(content(0.9))
                            .child(format!("{number}. {title}")),
                    )
                    .when(!line.is_empty(), |d| d.child(slack_text(line, false)))
                    .when(!controls.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .children(controls),
                        )
                    })
                    .children(refused)
                    .children(busy)
                    .children(said),
            )
            .into_any_element()
    }

    fn done(&self, step: Step) -> bool {
        self.slack
            .page
            .as_ref()
            .and_then(|p| p.checks.as_ref())
            .is_some_and(|checks| checks.iter().any(|(s, f)| *s == step && f.done()))
    }

    fn browser_row(&mut self, dot: &Dot, cx: &mut Context<Self>) -> AnyElement {
        let current = dot.browser_profile.clone();
        let listed = match &self.slack.profiles {
            Some(Ok(list)) => list.as_slice(),
            _ => &[],
        };
        let chosen = (!current.is_empty())
            .then(|| pick_profile(&current, listed).ok())
            .flatten();
        let several = listed.len() > 1;
        // With two or more, "the only profile" means none of them.
        let mut options: Vec<(String, SharedString, Option<AnyElement>)> = Vec::new();
        if !several {
            options.push((String::new(), "Only profile".into(), None));
        } else if current.is_empty() {
            options.push((String::new(), "Choose…".into(), None));
        }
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
        // A saved value Ardia did not list stays as a choice.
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
        let select = self.select_at(
            Align::Start,
            "slack-dot-profile",
            "Ardia profile",
            &current,
            options,
            Some(208.),
            cx,
            move |this, value, cx| {
                if !several || !value.is_empty() {
                    this.save_dot(json!({"browserProfile": value}), false, cx)
                }
            },
        );
        let button = new_profile_button("slack-dot-new-profile", ready).when(ready, |d| {
            d.on_click(cx.listener(|this, _, window, cx| this.open_dot_new_profile(window, cx)))
        });
        let mut controls = vec![
            select,
            button.into_any_element(),
            self.slack_button("slack-sign-in", "Check sign-in", cx, Self::check_sign_in),
        ];
        if let Some(ops) = self.profile_ops.clone() {
            controls.push(self.slack_button(
                "slack-open-ardia",
                "Open Ardia",
                cx,
                move |this, cx| {
                    let ops = ops.clone();
                    this.step_work(
                        Step::Browser,
                        "Opening Ardia…",
                        move |_| ops.ardia_open(),
                        |_, (), _| Some("Sign in to Slack there, then Check sign-in.".into()),
                        cx,
                    )
                },
            ));
        }
        controls.extend(reason.map(|why| slack_text(why, false)));
        let created = self.slack.page.as_ref().and_then(|p| p.created.as_ref());
        controls.extend(created.map(|name| {
            let text = format!("{name} was created in Ardia. Open Ardia to sign in.");
            slack_text(text, true)
        }));
        // As after a second profile was made in Ardia itself.
        if current.is_empty() && several {
            controls.push(
                div()
                    .debug_selector(|| "slack-dot-profile-unclear".into())
                    .min_w_0()
                    .max_w_full()
                    .child(slack_text(
                        "Ardia has several profiles. Choose the one signed in to Slack: until then messages are not sent by the browser.",
                        true,
                    ))
                    .into_any_element(),
            );
        }
        self.step_row(1, Step::Browser, "Slack in Ardia", controls)
    }

    fn app_row(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (by_hand, config_token, app_token) = match self.slack.page.as_ref() {
            Some(p) => (
                p.by_hand,
                p.fields.config_token.clone(),
                p.fields.app_token.clone(),
            ),
            None => return div().into_any_element(),
        };
        let toggle = |this: &mut Self, cx: &mut Context<Self>| {
            if let Some(page) = this.slack.page.as_mut() {
                page.by_hand = !page.by_hand;
            }
            cx.notify();
        };
        let mut controls = Vec::new();
        if by_hand {
            controls.push(slack_text("Create the app with the filled-in manifest. Under Basic Information > App-Level Tokens make a token with connections:write and paste it here.", false));
            controls.push(self.slack_link(
                "slack-manifest",
                "Open the filled-in form",
                oauth::by_hand_url,
                cx,
            ));
            controls.push(
                field_box("slack-app-token", &app_token)
                    .w(px(260.))
                    .into_any_element(),
            );
            controls.push(
                self.slack_button("slack-app-token-save", "Save", cx, |this, cx| {
                    this.paste_token(Pasted::App, cx)
                }),
            );
            controls.push(self.slack_button("slack-by-hand", "Back", cx, toggle));
        } else if self.done(Step::App) {
            controls.push(self.slack_button("slack-by-hand", "Use another app…", cx, toggle));
        } else {
            controls.push(slack_text("Under \"Your App Configuration Tokens\" choose Generate Token, copy the Access Token and paste it. It is used once and not saved.", false));
            controls.push(self.slack_link(
                "slack-config-page",
                "Open Slack's page",
                || oauth::APPS_PAGE.to_owned(),
                cx,
            ));
            controls.push(
                field_box("slack-config-token", &config_token)
                    .w(px(260.))
                    .into_any_element(),
            );
            controls.push(self.slack_button(
                "slack-create-app",
                "Create the app",
                cx,
                Self::create_slack_app,
            ));
            controls.push(self.slack_button("slack-by-hand", "Create it by hand", cx, toggle));
        }
        self.step_row(2, Step::App, "Slack app", controls)
    }

    fn allow_row(&mut self, app_id: String, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = self.slack.page.as_ref() else {
            return div().into_any_element();
        };
        let (made, field) = (page.app.is_some(), page.fields.bot_token.clone());
        let app_id = page.app.as_ref().map_or(app_id, |app| app.app_id.clone());
        let waiting = matches!(page.busy, Some((Step::Allow, _))) && made;
        let paste = page.paste_bot || (!made && !self.done(Step::Allow));
        let mut controls = Vec::new();
        if waiting {
            controls.push(
                secondary_button("slack-allow-stop", "Stop", false, false)
                    .child("Stop")
                    .on_click(cx.listener(|this, _, _, _| {
                        if let Some(page) = &this.slack.page {
                            page.stop.store(true, Ordering::SeqCst);
                        }
                    }))
                    .into_any_element(),
            );
        } else if made {
            controls.push(self.slack_button(
                "slack-allow",
                "Allow in Slack",
                cx,
                Self::allow_slack_app,
            ));
        }
        if paste {
            controls.push(slack_text(
                "Install the app in your workspace and paste its Bot User OAuth Token.",
                false,
            ));
            controls.push(self.slack_link(
                "slack-install-page",
                "Open the install page",
                move || oauth::install_page(&app_id),
                cx,
            ));
            controls.push(
                field_box("slack-bot-token", &field)
                    .w(px(260.))
                    .into_any_element(),
            );
            controls.push(
                self.slack_button("slack-bot-token-save", "Save", cx, |this, cx| {
                    this.paste_token(Pasted::Bot, cx)
                }),
            );
        } else {
            controls.push(self.slack_button(
                "slack-paste-bot",
                "Paste a token instead",
                cx,
                |this, cx| {
                    if let Some(page) = this.slack.page.as_mut() {
                        page.paste_bot = true;
                    }
                    cx.notify();
                },
            ));
        }
        self.step_row(3, Step::Allow, "Allow it in your workspace", controls)
    }

    fn dot_row(&mut self, dot: &Dot, owner_known: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut controls = Vec::new();
        if dot.user_id.is_empty() {
            controls.push(
                div()
                    .debug_selector(|| "slack-dot-connect".into())
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(slack_text(setup::CONNECT_DOT, true))
                    .child(slack_text(setup::CONNECT_RISK, false))
                    .into_any_element(),
            );
        }
        let people = match self.slack.page.as_ref().and_then(|p| p.people.clone()) {
            Some(Ok(people)) => people,
            Some(Err(error)) => {
                controls.push(slack_text(error, true));
                return self.step_row(4, Step::Dot, "Your Dot", controls);
            }
            None => return self.step_row(4, Step::Dot, "Your Dot", controls),
        };
        let pictures = self.slack.page.as_ref().map(|p| p.pictures.clone());
        let picture = |member: &setup::Member| {
            let image = pictures.as_ref()?.get(member.picture.as_ref()?)?;
            Some(img(image.clone()).size_4().rounded_sm().into_any_element())
        };
        let choices = |members: &[setup::Member], current: &str| {
            let mut out: Vec<(String, SharedString, Option<AnyElement>)> = members
                .iter()
                .map(|m| {
                    let twice = members.iter().filter(|o| o.name == m.name).count() > 1;
                    let label = if twice || m.username != m.name {
                        format!("{} (@{})", m.name, m.username)
                    } else {
                        format!("@{}", m.name)
                    };
                    (m.id.clone(), label.into(), picture(m))
                })
                .collect();
            if current.is_empty() {
                out.insert(0, (String::new(), "Choose…".into(), None));
            } else if !members.iter().any(|m| m.id == current) {
                out.push((
                    current.to_owned(),
                    format!("{current} (not found)").into(),
                    None,
                ));
            }
            out
        };
        // The one clear match is selected already; "Use" confirms it, as a row saves at once.
        let likely = people.match_for(dot);
        let shown = likely.map_or(dot.user_id.clone(), |member| member.id.clone());
        if let Some(member) = likely {
            let id = member.id.clone();
            let label = format!("Use @{}", member.name);
            controls.push(
                self.slack_button("slack-likely-dot", label, cx, move |this, cx| {
                    this.choose_dot(id.clone(), cx)
                }),
            );
        }
        controls.push(self.select_at(
            Align::Start,
            "slack-dot-user",
            "Your Dot",
            &shown,
            choices(&people.bots, &shown),
            Some(240.),
            cx,
            |this, user, cx| {
                if !user.is_empty() {
                    this.choose_dot(user, cx)
                }
            },
        ));
        if !owner_known || !dot.owner_user_id.is_empty() {
            controls.push(slack_text("Its owner, you:", false));
            controls.push(self.select_at(
                Align::Start,
                "slack-dot-owner",
                "You in Slack",
                &dot.owner_user_id,
                choices(&people.humans, &dot.owner_user_id),
                Some(208.),
                cx,
                |this, user, cx| {
                    if !user.is_empty() {
                        this.save_dot(json!({"ownerUserId": user}), true, cx)
                    }
                },
            ));
        }
        if !dot.user_id.is_empty() {
            controls.push(slack_text(
                "Choosing another Dot replaces this one: the channel and texts stay, its threads are no longer watched.",
                false,
            ));
        }
        self.step_row(4, Step::Dot, "Your Dot", controls)
    }

    fn channel_row(&mut self, dot: &Dot, cx: &mut Context<Self>) -> AnyElement {
        let mut controls = Vec::new();
        if dot.channel.is_empty() && self.done(Step::Dot) {
            let label = format!("Create #{} (private)", setup::CHANNEL_NAME);
            controls.push(self.slack_button(
                "slack-create-channel",
                label,
                cx,
                Self::make_dot_channel,
            ));
        }
        let channels = match self.slack.page.as_ref().and_then(|p| p.channels.clone()) {
            Some(Ok(channels)) => channels,
            Some(Err(error)) => {
                controls.push(slack_text(error, true));
                Vec::new()
            }
            None => Vec::new(),
        };
        if !channels.is_empty() || !dot.channel.is_empty() {
            let full = channels.len() >= MAX_CHANNELS;
            let known = channels.iter().any(|(id, _)| *id == dot.channel);
            let mut options: Vec<(String, SharedString, Option<AnyElement>)> = channels
                .into_iter()
                .map(|(id, name)| (id, format!("#{name}").into(), None))
                .collect();
            if dot.channel.is_empty() {
                options.insert(0, (String::new(), "Choose…".into(), None));
            } else if !known {
                options.push((dot.channel.clone(), dot.channel.clone().into(), None));
            }
            controls.push(self.select_at(
                Align::Start,
                "slack-dot-channel",
                "Channel",
                &dot.channel,
                options,
                Some(240.),
                cx,
                |this, channel, cx| {
                    if !channel.is_empty() {
                        this.save_dot(json!({"dotChannel": channel}), true, cx)
                    }
                },
            ));
            if full {
                controls.push(slack_text("Only the first channels are listed.", false));
            }
        }
        if !dot.channel.is_empty() && self.done(Step::Dot) && !self.done(Step::Channel) {
            controls.push(
                self.slack_button("slack-invite", "Invite them", cx, move |this, cx| {
                    let Some(dot) = this.saved_dot() else {
                        return;
                    };
                    this.step_work(
                        Step::Channel,
                        "Inviting…",
                        move |ctx| setup::invite(&ctx, &dot),
                        |_, by_hand, _| by_hand,
                        cx,
                    )
                }),
            );
        }
        self.step_row(5, Step::Channel, "Channel", controls)
    }

    fn test_row(&mut self, dot: &Dot, cx: &mut Context<Self>) -> AnyElement {
        let mut controls = Vec::new();
        if dot.usable() && self.slack.page.as_ref().is_some_and(|p| p.test_next) {
            controls.push(
                div()
                    .debug_selector(|| "slack-test-next".into())
                    .min_w_0()
                    .max_w_full()
                    .child(slack_text(
                        "You replaced this Dot. Send a test message to see that the new one answers.",
                        true,
                    ))
                    .into_any_element(),
            );
        }
        if dot.usable() {
            controls.push(self.slack_button(
                "slack-test-dot",
                "Send a test message",
                cx,
                |this, cx| {
                    if let Some(page) = this.slack.page.as_mut() {
                        page.test_next = false;
                    }
                    this.ask_dot(setup::TEST_QUESTION, false, cx)
                },
            ));
            controls.push(slack_text("The message is typed as you, in this Dot's channel only. Slack's rules do not clearly allow typing for you by a program.", false));
        }
        if let Some(asked) = self.slack.page.as_ref().and_then(|p| p.asked.as_ref()) {
            let mut list = div().w_full().flex().flex_col().gap_1();
            for tick in Tick::ALL {
                let result = asked.ticks.iter().find(|(t, _)| *t == tick).map(|(_, r)| r);
                let (mark, color, text) = match result {
                    Some(Ok(())) => ("✓", green(), tick.label().to_owned()),
                    Some(Err(why)) => ("!", amber(), format!("{}: {why}", tick.label())),
                    None => ("·", content(0.4), tick.label().to_owned()),
                };
                list = list.child(
                    div()
                        .flex()
                        .gap_2()
                        .text_size(px(12.))
                        .child(div().w(px(12.)).text_color(color).child(mark))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(content(0.7))
                                .child(text),
                        ),
                );
            }
            controls.push(list.into_any_element());
        }
        self.step_row(6, Step::Test, "Test", controls)
    }

    /// The open Dot: the six steps, then what the owner may change any time.
    pub(super) fn dot_page(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dot = self.page_dot()?;
        let info = self.slack.info.as_ref()?.as_ref().ok()?;
        let (app_id, owner_known) = (info.app_id.clone(), info.owner_known);
        let page = self.slack.page.as_ref()?;
        let [name, instructions, plugins] = [
            page.fields.name.clone(),
            page.fields.instructions.clone(),
            page.fields.plugins.clone(),
        ];
        let (unread, removing) = (page.plugins_unread, page.removing);
        let refused = page.refused.clone();
        let refused_at = |fields: &[&str]| {
            let (field, why) = refused.as_ref()?;
            fields.contains(field).then(|| refusal(why))
        };
        let dialog = page.new_profile.as_ref().map(|(dialog, _)| dialog.clone());
        let steps = [
            self.browser_row(&dot, cx),
            self.app_row(cx),
            self.allow_row(app_id, cx),
            self.dot_row(&dot, owner_known, cx),
            self.channel_row(&dot, cx),
            self.test_row(&dot, cx),
        ];
        let routes = RouteChoice::ALL
            .map(|r| (r.key().to_owned(), r.label().into(), None))
            .into();
        let route = self.select_at(
            Align::Start,
            "slack-dot-route",
            "How messages are sent",
            dot.route.key(),
            routes,
            Some(208.),
            cx,
            |this, route, cx| this.save_dot(json!({"route": route}), false, cx),
        );
        let mut ask = Vec::new();
        if unread {
            ask.push(slack_text(
                "Written by your Dot. Read it first: it becomes part of your Monos' rules.",
                true,
            ));
            ask.push(self.slack_button(
                "slack-keep-plugins",
                "Keep this list",
                cx,
                Self::keep_plugins,
            ));
        } else if dot.usable() {
            ask.push(
                self.slack_button("slack-ask-plugins", "Ask Dot", cx, |this, cx| {
                    this.ask_dot(setup::PLUGINS_QUESTION, true, cx)
                }),
            );
        }
        let remove = if removing {
            "Really remove it and its threads?"
        } else {
            "Remove this Dot"
        };
        Some(
            div()
                .id("slack-dot-page")
                .debug_selector(|| "slack-dot-page".into())
                .flex()
                .flex_col()
                .gap_1()
                .py_2()
                .pl_3()
                .children(steps)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .pt_2()
                        .child(labelled("Name").child(field_box("slack-dot-name", &name)).children(refused_at(&["name"])))
                        .child(
                            labelled("Instructions for every task")
                                .child(text_box("slack-dot-instructions", &instructions)).children(refused_at(&["instructions"])),
                        )
                        .child(
                            labelled("Plugins it has")
                                .child(text_box("slack-dot-plugins", &plugins)).children(refused_at(&["plugins"]))
                                .children(ask),
                        )
                        .child(
                            labelled("How messages are sent")
                                .child(route)
                                .children(refused_at(&["route"]))
                                .child(slack_text("Automatic types in your browser. When nothing could be typed, the bot posts the message so it is not lost, but Dot does not answer messages of a bot: then open Slack and write to it yourself.", false)),
                        )
                        .child(div().flex().child(self.slack_button(
                            "slack-remove-dot",
                            remove,
                            cx,
                            Self::remove_dot,
                        ))),
                )
                .children(dialog)
                .into_any_element(),
        )
    }
}

/// Why a change was not saved.
fn refusal(why: &str) -> AnyElement {
    crate::cloud_dialog_ui::alert("slack-dot-refused", why.to_owned()).into_any_element()
}

fn green() -> gpui::Hsla {
    gpui::rgb(0x4ade80).into()
}

fn amber() -> gpui::Hsla {
    gpui::rgb(0xfbbf24).into()
}
