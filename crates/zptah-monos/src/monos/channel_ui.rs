//! The Threads channel (spec 10.1, 10.2): the virtualized list of root posts, the filter bar and
//! the main composer. One implementation draws it in the main window and in the floating panel;
//! the surface only differs in the filter control (a bar or a button with a popover) and in what
//! opening a post does (the owner of the panel decides, through [`OpenThreadRequest`]).
use super::channel::{ChannelChip, ChannelFrom};
use super::*;
use crate::conversation::{MonoComposer, MonoComposerMode, MonoDraftSubmitted};
use crate::popover::{Choice, ChoiceEvent, Choices};
use gpui::{
    FollowMode, FontWeight, Hsla, KeyBinding, ListAlignment, ListOffset, ListState, actions, list,
};
use monocode_core::mono::threads::{MonoThread, RootBody, ThreadSource, ThreadStatus};
use std::{cell::Cell, rc::Rc};

actions!(mono_threads, [NextThread, PreviousThread]);

/// The key context of the Mono view, the thread page and the floating panel (T13).
pub const KEY_CONTEXT: &str = "MonoThreads";
/// The widest the channel and its composer grow in the column.
const COLUMN: f32 = 880.;
/// Right inset of the main filter bar: the 24px Mono settings gear sits 10px from the edge.
const FILTER_BAR_GEAR_CLEARANCE: f32 = 44.;
/// The space between the last post (or reply) and the composer below it: what a Single Mono
/// chat keeps under its last row (the transcript's bottom inset, owner's request; the mockup's
/// 20 px is smaller).
pub(crate) const COMPOSER_GAP: f32 = crate::transcript::BOTTOM_INSET;

/// `secondary-shift-]` and `secondary-shift-[` walk the filtered list. They sit in their own
/// context, so inside the Mono view they win over the tab keys of the workspace.
pub fn bind_keys(cx: &mut App) {
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    let context = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new(&format!("{modifier}-shift-]"), NextThread, context),
        KeyBinding::new(&format!("{modifier}-}}"), NextThread, context),
        KeyBinding::new(&format!("{modifier}-shift-["), PreviousThread, context),
        KeyBinding::new(&format!("{modifier}-{{"), PreviousThread, context),
    ]);
}

/// The window that draws a thread or a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    Main,
    Floating,
}

/// A composer's backing conversation belongs to one place: a conversation measures one
/// viewport, so the channel and the thread page of the main window each have their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    MainChannel,
    MainThread,
    /// The floating panel's channel.
    Floating,
    /// The floating panel's thread page: its own draft, so a reply never reaches the channel's
    /// composer (each composer listens to the conversation it was made with).
    FloatingThread,
}
/// The `Slot::key` of every slot, for the cleanup of a deleted Mono's drafts.
pub(super) const SLOT_KEYS: [&str; 4] = ["main", "thread", "floating", "floating-thread"];
/// The setting that remembers the draft session of a Mono and a slot key.
pub(super) fn reply_pick_setting(thread: &str) -> String {
    format!("mono-thread-choice:{thread}")
}
fn parse_reply_pick(text: &str) -> Option<threads::ChatChoice> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let text_of = |k: &str| value.get(k)?.as_str().map(str::to_owned);
    Some(threads::ChatChoice {
        harness: text_of("harness")?,
        model: text_of("model"),
        effort: text_of("effort"),
        access: serde_json::from_value(value.get("access")?.clone()).ok()?,
        account: text_of("account"),
    })
}
pub(super) fn draft_setting(mono: &str, slot_key: &str) -> String {
    format!("mono-draft-session:{mono}:{slot_key}")
}
impl Slot {
    /// The Mono's main composers: what is picked there is the Mono's own choice. The composers of
    /// a thread's reply are not: their picks belong to that thread.
    pub(super) fn is_channel(self) -> bool {
        matches!(self, Self::MainChannel | Self::Floating)
    }
    fn key(self) -> &'static str {
        match self {
            Self::MainChannel => "main",
            Self::MainThread => "thread",
            Self::Floating => "floating",
            Self::FloatingThread => "floating-thread",
        }
    }
    pub fn surface(self) -> Surface {
        match self {
            Self::Floating | Self::FloatingThread => Surface::Floating,
            _ => Surface::Main,
        }
    }
}

/// What the Threads surface keeps in memory besides the channel data.
#[derive(Default)]
pub struct ThreadUi {
    /// The main window's channel of each Threads Mono.
    pub panels: HashMap<String, Entity<ChannelPanel>>,
    /// The main window's thread page: the thread it shows and its view.
    pub page: Option<(String, Entity<super::thread_page::ThreadPage>)>,
    drafts: HashMap<(String, Slot), Entity<Conversation>>,
    /// What listens to each draft, dropped with it.
    draft_subs: HashMap<(String, Slot), Vec<Subscription>>,
    drafting: HashSet<(String, Slot)>,
    /// The thread each reply composer shows now (it is one draft per place, shared by the
    /// report threads shown there).
    reply_shown: HashMap<(String, Slot), String>,
    /// Reply composers that still wait to take the values of their thread.
    reply_pending: HashSet<(String, Slot)>,
    /// What was picked in a reply composer, by thread id (`None`: nothing stored). The store
    /// keeps it under `reply_pick_setting` until the thread has its session.
    reply_picks: HashMap<String, Option<super::threads::ChatChoice>>,
    /// The picks are read from the store once, in the background; drawing never asks the store.
    reply_picks_started: bool,
    reply_picks_loaded: bool,
    /// The session each shown thread is pinned with.
    pub pins: HashMap<String, i64>,
    /// Which surface drew a thread last, for the one-viewport rule.
    pub viewport: HashMap<String, Surface>,
    /// The row the thread page scrolls to once its transcript is loaded.
    pub scroll_to: Option<(String, usize)>,
    /// A session page opened from this thread offers "Back to thread".
    pub back_to_thread: Option<String>,
    /// The thread each Mono's floating panel had open, for a panel made after a hide.
    pub remembered: HashMap<String, String>,
    /// Rows of threads outside the loaded pages, read in the background for the thread page so a
    /// draw never waits for the database. The live changes keep them current.
    pub(super) rows: HashMap<String, MonoThread>,
    rows_loading: HashSet<String>,
    /// Threads whose view a page asked to load and did not get yet (or failed to get), so a
    /// failed load is not asked again by every draw. Cleared when the view is dropped.
    pub view_asked: HashSet<String>,
    /// Test hooks that hold the end of a background read until the test lets it go.
    #[cfg(any(test, feature = "test-support"))]
    pub gates: ReadGates,
}

/// Which background read of the Threads surface a test holds.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct ReadGates {
    /// The next page of the channel.
    pub page: Option<async_channel::Receiver<()>>,
    /// The thread that needs input, read for a dock click.
    pub needs_input: Option<async_channel::Receiver<()>>,
}

/// Lets one held read finish.
#[cfg(any(test, feature = "test-support"))]
pub struct ReadRelease(async_channel::Sender<()>);

#[cfg(any(test, feature = "test-support"))]
impl ReadRelease {
    pub(super) fn new(sender: async_channel::Sender<()>) -> Self {
        Self(sender)
    }
    pub fn release(self) {
        let _ = self.0.send_blocking(());
    }
}

/// Waits for the gate of a read, when a test holds it.
#[cfg(any(test, feature = "test-support"))]
pub(super) async fn pass_gate(gate: Option<async_channel::Receiver<()>>) {
    if let Some(gate) = gate {
        let _ = gate.recv().await;
    }
}

/// A post of the channel asked to open its thread.
pub struct OpenThreadRequest {
    pub thread: String,
    pub scroll_to_row: Option<usize>,
}

/// How a post opens its thread: the thread id and the row to scroll to.
pub(super) type OpenFn = Rc<dyn Fn(&str, Option<usize>, &mut Window, &mut App)>;

/// What a button of a chat message asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChatAct {
    /// Send a failed message again.
    Retry,
    /// Give up on a failed message.
    Dismiss,
    /// Open the main session, where its question is answered.
    OpenSession,
}

/// How a chat message acts: the button and the id of the chat row.
pub(super) type ChatActFn = Rc<dyn Fn(ChatAct, &str, &mut Window, &mut App)>;

// ---- Text and look of a post ----

pub(super) fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

pub(super) fn status_label(status: ThreadStatus) -> &'static str {
    match status {
        ThreadStatus::Running => "Running",
        ThreadStatus::NeedsInput => "Needs input",
        ThreadStatus::Failed => "Failed",
        ThreadStatus::Limit => "Limit",
        ThreadStatus::Done => "Done",
        ThreadStatus::Quiet => "Quiet",
    }
}

/// The status pill, in the colors of the approved mockup.
pub(super) fn status_pill(status: ThreadStatus) -> gpui::Div {
    let (bg, fg) = match status {
        ThreadStatus::Running => (0x3a3116, 0xf2c94c),
        ThreadStatus::NeedsInput => (0x3b1f2b, 0xff8fb1),
        ThreadStatus::Failed => (0x3b1f1f, 0xff8a8a),
        ThreadStatus::Limit => (0x3a2a16, 0xf2a24c),
        ThreadStatus::Done => (0x1f3329, 0x7bd39c),
        ThreadStatus::Quiet => (0x2c2d2f, 0x999999),
    };
    let label = status_label(status);
    div()
        .debug_selector(move || format!("thread-status-{label}"))
        .flex_shrink_0()
        .px(px(7.))
        .py(px(1.))
        .rounded(px(5.))
        .text_size(px(11.))
        .bg(hex(bg))
        .text_color(hex(fg))
        .child(label)
}

fn local(ms: u64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::TimeZone::timestamp_millis_opt(&chrono::Local, ms as i64).single()
}

/// "09:05" in local time.
pub(super) fn clock(ms: u64) -> String {
    local(ms).map_or_else(String::new, |t| t.format("%H:%M").to_string())
}

/// The day separator of a post (spec 10.1): "Today", "Yesterday", the date within a week, else
/// "Earlier".
pub(super) fn day_label(at: u64, now: u64) -> String {
    let (Some(at), Some(now)) = (local(at), local(now)) else {
        return "Earlier".into();
    };
    let days = (now.date_naive() - at.date_naive()).num_days();
    match days {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => at.format("%b %-d").to_string(),
        _ => "Earlier".into(),
    }
}

/// What a post says: the report with its run line, else the root text.
pub fn post_body(row: &MonoThread) -> String {
    let Some(stored) = row.root_body.as_deref() else {
        return row.root_excerpt.clone();
    };
    let body = RootBody::parse(stored);
    match body.run {
        Some(run) => format!("{} \u{b7} {}", run.describe(row.source, clock), body.text),
        None => body.text,
    }
}

/// The icon that says where a thread came from. A Mono has one human, so no avatar.
fn source_icon(source: ThreadSource) -> &'static str {
    match source {
        ThreadSource::Single | ThreadSource::You | ThreadSource::Main | ThreadSource::Chat => {
            "message-square"
        }
        ThreadSource::Habit => "refresh-cw",
        ThreadSource::Heartbeat => "clock",
        ThreadSource::Workflow => "git-branch",
        ThreadSource::Mono => "bot",
    }
}

/// A small badge with the thread's origin icon.
fn source_badge(row: &MonoThread) -> AnyElement {
    div()
        .debug_selector(|| "post-source-badge".into())
        .size(px(24.))
        .flex_shrink_0()
        .rounded(px(6.))
        .bg(content(0.06))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(source_icon(row.source), 14.))
        .into_any_element()
}

/// The excerpt line of a reply match, the match highlighted.
fn highlighted(text: &str, query: &str) -> gpui::Div {
    let line = div()
        .debug_selector(|| "channel-excerpt".into())
        .mt(px(2.))
        .flex()
        .flex_wrap()
        .text_size(px(13.))
        .text_color(content(0.6));
    let lower = text.to_lowercase();
    let needle = query.trim().to_lowercase();
    // The lowercase text may differ in byte length from the original (some letters change width):
    // the match is trusted only when both agree.
    let at = (!needle.is_empty() && lower.len() == text.len())
        .then(|| lower.find(&needle))
        .flatten()
        .filter(|at| text.is_char_boundary(*at) && text.is_char_boundary(at + needle.len()));
    match at {
        Some(at) => line
            .child(text[..at].to_owned())
            .child(
                div()
                    .px(px(2.))
                    .rounded(px(3.))
                    .bg(hex(0x3a3116))
                    .text_color(hex(0xf2c94c))
                    .child(text[at..at + needle.len()].to_owned()),
            )
            .child(text[at + needle.len()..].to_owned()),
        None => line.child(text.to_owned()),
    }
}

/// What one post needs.
pub(super) struct Post<'a> {
    pub row: &'a MonoThread,
    pub excerpt: Option<(&'a str, usize)>,
    pub query: &'a str,
    pub selected: bool,
    pub separator: Option<String>,
    pub mascot: &'a str,
    pub color: u32,
    /// Show the compact row for replies and a status (the channel); the thread page's root post
    /// has none.
    pub thread_row: bool,
    pub open: Option<OpenFn>,
    /// What the buttons of a chat message do (the channel only).
    pub act: Option<ChatActFn>,
}

fn thread_row(post: &Post, group: SharedString) -> gpui::Stateful<gpui::Div> {
    let row = post.row;
    let replies = match row.reply_count {
        0 => None,
        1 => Some("1 reply".to_owned()),
        n => Some(format!("{n} replies")),
    };
    div()
        .id(SharedString::from(format!("thread-row-{}", row.id)))
        .debug_selector({
            let id = row.id.clone();
            move || format!("thread-row-{id}")
        })
        .mt(px(6.))
        .py(px(4.))
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .when(row.unread, |d| {
            d.child(
                div()
                    .debug_selector(|| "thread-unread-dot".into())
                    .size(px(7.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(hex(0x5b8cff)),
            )
        })
        .child(
            div()
                .size(px(22.))
                .flex_shrink_0()
                .rounded(px(5.))
                .bg(hex(0x2f3a33))
                .flex()
                .items_center()
                .justify_center()
                .child(avatar::avatar(post.mascot, post.color, "idle", 18., true)),
        )
        .when_some(replies, |d, text| {
            d.child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(hex(0x6ea8ff))
                    .child(text),
            )
        })
        .child(status_pill(row.status))
        .when(row.reply_count > 0, |d| {
            let ago = browser_ui::ago(row.last_activity_at);
            // Hidden with `invisible`, which keeps their place and so cannot change the row's
            // layout between prepaint and paint. `display: none` here crashed (a hover style that
            // sets `display` reads a different hover state in the two phases).
            d.child(
                div()
                    .invisible()
                    .group_hover(group.clone(), |s| s.visible())
                    .text_size(px(12.5))
                    .text_color(content(0.5))
                    .child(
                        div()
                            .debug_selector(|| "thread-row-last-reply".into())
                            .child(format!("Last reply {ago}")),
                    ),
            )
            .child(
                div()
                    .invisible()
                    .ml_auto()
                    .group_hover(group.clone(), |s| s.visible())
                    .child(
                        div()
                            .debug_selector(|| "thread-row-chevron".into())
                            .child(icon("chevron-right", 14.)),
                    ),
            )
        })
}

/// The day separator (when there is one) and the 880 px column around one post or chat message.
fn framed(separator: Option<String>, element: impl IntoElement) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .px(px(16.))
        .when_some(separator, |d, label| {
            d.child(
                div()
                    .w_full()
                    .max_w(px(COLUMN))
                    .mt(px(16.))
                    .mb(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(11.))
                    .text_color(content(0.45))
                    .child(div().flex_1().h(px(1.)).bg(content(0.1)))
                    .child(label)
                    .child(div().flex_1().h(px(1.)).bg(content(0.1))),
            )
        })
        .child(div().w_full().max_w(px(COLUMN)).child(element))
        .into_any_element()
}

/// A plain chat message of the main channel: the message pair, never a thread row. It takes no
/// click (there is no thread page to open) and no selection.
fn chat_post(post: Post) -> AnyElement {
    let element = super::channel_chat::chat_element(&post);
    framed(post.separator, element)
}

/// One post of the channel: day separator, avatar, author, time, body, the highlighted excerpt of
/// a reply match and the compact thread row. No bubble and no hover toolbar.
pub(super) fn post_element(ix: usize, post: Post) -> AnyElement {
    let row = post.row;
    let group: SharedString = format!("post-{}", row.id).into();
    let id = row.id.clone();
    let scroll = post.excerpt.map(|(_, at)| at);
    if row.source == ThreadSource::Chat {
        return chat_post(post);
    }
    let show_row = post.thread_row && (row.reply_count > 0 || row.status != ThreadStatus::Quiet);
    let body = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(source_badge(row))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(14.5))
                                .child(row.author.clone()),
                        )
                        .child(
                            div()
                                .ml(px(8.))
                                .text_size(px(12.))
                                .text_color(content(0.45))
                                .child(clock(row.created_at)),
                        ),
                ),
        )
        .child(
            div()
                .mt(px(4.))
                .text_size(px(14.5))
                .line_height(px(21.))
                .line_clamp(if post.thread_row { 8 } else { 40 })
                .child(post_body(row)),
        )
        .when_some(post.excerpt, |d, (text, _)| {
            d.child(highlighted(text, post.query))
        })
        .when(show_row, |d| d.child(thread_row(&post, group.clone())));
    let selector = format!("channel-post-{}", row.id);
    let element = div()
        .id(SharedString::from(format!("post-{ix}-{}", row.id)))
        .debug_selector(move || selector.clone())
        .group(group)
        .flex()
        .flex_col()
        .px(px(14.))
        .py(px(8.))
        .rounded(px(8.))
        .cursor_pointer()
        .when(post.selected, |d| d.bg(content(0.12)))
        .when(!post.selected, |d| d.hover(|s| s.bg(content(0.05))))
        .child(body)
        .when_some(post.open, |d, open| {
            d.on_click(move |_, window, cx| open(&id, scroll, window, cx))
        });
    framed(post.separator, element)
}

// ---- Monos side: what the channel reads and the drafts ----

/// One display item of the channel.
pub struct ChannelItem {
    pub row: MonoThread,
    pub excerpt: Option<(String, usize)>,
    /// The activity time of the item above, for the day separator.
    pub above: Option<u64>,
}

impl Monos {
    /// How many items the channel shows: the hits while searching, else the loaded threads.
    pub fn channel_len(&self, mono: &str) -> usize {
        self.threads.channels.get(mono).map_or(0, |c| {
            if c.filter.searching() {
                c.hits.len()
            } else {
                c.loaded.len()
            }
        })
    }
    /// The item at `ix` of the display order: oldest first, or the best hit first.
    pub fn channel_item(&self, mono: &str, ix: usize) -> Option<ChannelItem> {
        let c = self.threads.channels.get(mono)?;
        if c.filter.searching() {
            let hit = c.hits.get(ix)?;
            return Some(ChannelItem {
                row: hit.thread.clone(),
                excerpt: hit.excerpt.clone(),
                above: None,
            });
        }
        let at = c.loaded.len().checked_sub(ix + 1)?;
        Some(ChannelItem {
            row: c.loaded[at].clone(),
            excerpt: None,
            above: at
                .checked_add(1)
                .and_then(|above| c.loaded.get(above))
                .map(|r| r.last_activity_at),
        })
    }
    fn channel_first_id(&self, mono: &str) -> Option<String> {
        self.channel_item_id(mono, 0)
    }
    fn channel_item_id(&self, mono: &str, ix: usize) -> Option<String> {
        let c = self.threads.channels.get(mono)?;
        if c.filter.searching() {
            c.hits.get(ix).map(|h| h.thread.id.clone())
        } else {
            let at = c.loaded.len().checked_sub(ix + 1)?;
            Some(c.loaded[at].id.clone())
        }
    }
    fn channel_index_of(&self, mono: &str, thread: &str) -> Option<usize> {
        let c = self.threads.channels.get(mono)?;
        if c.filter.searching() {
            c.hits.iter().position(|h| h.thread.id == thread)
        } else {
            c.loaded
                .iter()
                .position(|r| r.id == thread)
                .map(|at| c.loaded.len() - 1 - at)
        }
    }
    fn channel_rev(&self, mono: &str) -> u64 {
        self.threads.channels.get(mono).map_or(0, |c| c.rev)
    }
    /// Starts the first read of a Mono's channel the first time it is shown.
    pub(super) fn ensure_channel(&mut self, mono: &str, cx: &mut Context<Self>) {
        self.load_reply_picks(cx);
        if !self.threads.channels.get(mono).is_some_and(|c| c.started) {
            self.load_first_page(mono, cx);
        }
    }

    /// A deleted Mono's channel, thread page and composers are dropped. Its draft sessions are
    /// deleted with it by the ordered writer (they are found by their settings there).
    pub(super) fn forget_thread_ui(&mut self, mono: &str) {
        let ui = &mut self.thread_ui;
        ui.panels.remove(mono);
        ui.remembered.remove(mono);
        ui.drafts.retain(|(owner, _), _| owner != mono);
        ui.draft_subs.retain(|(owner, _), _| owner != mono);
        ui.drafting.retain(|(owner, _)| owner != mono);
        ui.page = None;
        ui.back_to_thread = None;
        // The picks of its threads (the writer deletes their settings with the Mono's rows).
        let mut threads: Vec<String> = ui
            .reply_shown
            .iter()
            .filter(|((owner, _), _)| owner == mono)
            .map(|(_, thread)| thread.clone())
            .collect();
        if let Some(channel) = self.threads.channels.get(mono) {
            threads.extend(channel.loaded.iter().map(|r| r.id.clone()));
            threads.extend(channel.hits.iter().map(|h| h.thread.id.clone()));
        }
        for thread in threads {
            ui.reply_picks.remove(&thread);
        }
        ui.reply_shown.retain(|(owner, _), _| owner != mono);
        ui.reply_pending.retain(|(owner, _)| owner != mono);
        self.threads.channels.remove(mono);
    }

    /// The row of a thread: from the channel, a hit, a thread being made, else the store.
    pub fn thread_row(&self, mono: &str, thread: &str) -> Option<MonoThread> {
        if let Some(c) = self.threads.channels.get(mono) {
            if let Some(row) = c.loaded.iter().find(|r| r.id == thread) {
                return Some(row.clone());
            }
            if let Some(hit) = c.hits.iter().find(|h| h.thread.id == thread) {
                return Some(hit.thread.clone());
            }
        }
        if let Some(fresh) = self.threads.fresh.get(thread) {
            return Some(fresh.row.clone());
        }
        // A chat message of the main channel that is not answered yet.
        if let Some(chat) = self.threads.chat_rows.get(thread) {
            return Some(chat.clone());
        }
        self.thread_ui.rows.get(thread).cloned()
    }

    /// Reads the row of a thread that is not in memory (a thread page opened from a hotkey or a
    /// dock click) on the background executor, so drawing never touches the database.
    pub fn ensure_thread_row(&mut self, mono: &str, thread: &str, cx: &mut Context<Self>) {
        if self.thread_row(mono, thread).is_some()
            || !self.thread_ui.rows_loading.insert(thread.to_owned())
        {
            return;
        }
        let (store, ops, id) = (
            self.store.clone(),
            self.threads.ops.clone(),
            thread.to_owned(),
        );
        let work = cx.background_executor().spawn(async move {
            let db = locked(&store).ok()?;
            threads::row_of_thread(&db, &ops, &id)
        });
        let id = thread.to_owned();
        cx.spawn(async move |this, cx| {
            let row = work.await;
            let _ = this.update(cx, |this, cx| {
                this.thread_ui.rows_loading.remove(&id);
                if let Some(row) = row {
                    this.thread_ui.rows.insert(id, row);
                    this.changed(cx);
                }
            });
        })
        .detach();
    }

    /// The conversation behind a composer that has no thread session: a session made once for
    /// the Mono and the place, kept hidden from the lists and reused after a restart. Its model,
    /// effort and access are what the composer shows. `None` until it is loaded.
    pub fn ensure_draft(
        &mut self,
        mono: &str,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Conversation>> {
        let key = (mono.to_owned(), slot);
        if let Some(view) = self.thread_ui.drafts.get(&key) {
            return Some(view.clone());
        }
        if !self.thread_ui.drafting.insert(key.clone()) {
            return None;
        }
        let Some(row) = self.roster.get(mono).cloned() else {
            self.thread_ui.drafting.remove(&key);
            return None;
        };
        let (store, prefs) = (self.store.clone(), self.prefs.clone());
        let setting = draft_setting(mono, slot.key());
        // What the background step creates the session from; the Mono's values are read again
        // when the draft is attached.
        let snapshot = row.chat_defaults.clone();
        let work = cx.background_executor().spawn(async move {
            let db = locked(&store)?;
            if let Some(saved) = db
                .setting(&setting)?
                .and_then(|text| text.parse::<i64>().ok())
                && let Some(summary) = db.mono_session(saved)?
            {
                return Ok::<_, String>((summary, None));
            }
            let (summary, settings) =
                Self::create_chat_session(&db, &prefs, &row.label(), row.chat_defaults.as_ref())?;
            db.save_setting(&setting, &summary.id.to_string())?;
            Ok((summary, Some(settings)))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| this.draft_ready(key, snapshot, result, cx));
        })
        .detach();
        None
    }

    fn draft_ready(
        &mut self,
        key: (String, Slot),
        snapshot: Option<monocode_core::mono::ChatDefaults>,
        result: Result<(Session, Option<Settings>), String>,
        cx: &mut Context<Self>,
    ) {
        self.thread_ui.drafting.remove(&key);
        let (summary, settings) = match result {
            Ok(value) => value,
            Err(e) => {
                self.error = Some(e);
                self.changed(cx);
                return;
            }
        };
        let Some(mut mono) = self.roster.get(&key.0).cloned() else {
            // The Mono was deleted while its draft was being made: the session and its setting
            // would stay for good, so they go now.
            let store = self.store.clone();
            let setting = draft_setting(&key.0, key.1.key());
            let id = summary.id;
            cx.background_executor()
                .spawn(async move {
                    if let Ok(mut db) = locked(&store) {
                        let _ = db.delete(id);
                        let _ = db.delete_setting(&setting);
                    }
                })
                .detach();
            return;
        };
        if !self.roster.hidden_sessions.contains(&summary.id) {
            self.roster.hidden_sessions.push(summary.id);
            self.save(cx);
        }
        // A draft never carries the queue of the Mono: it is never sent from.
        mono.chief_rules = self.chief_enabled();
        mono.outbox.clear();
        let root = self.root.clone();
        let env = self
            .bridge
            .as_ref()
            .map(|b| b.environment(summary.id))
            .unwrap_or_default();
        let store = self.store.clone();
        let restored = settings.is_none();
        // A new draft shows the Mono's own account (a restored one takes it once it is read).
        let kind = Kind::parse(&summary.provider);
        let account = self
            .roster
            .get(&key.0)
            .filter(|m| m.chat_type == ChatType::Threads)
            .and_then(|m| m.chat_defaults.as_ref()?.account.clone())
            .and_then(|id| {
                let center = crate::accounts::get(cx)?.read(cx);
                (id == monocode_core::accounts::DEFAULT || center.book.exists(kind?, &id))
                    .then(|| center.profile(&id))
            });
        let saved_store = store.clone();
        let view = cx.new(|cx| Conversation::new(summary, store, cx));
        view.update(cx, |view, cx| {
            view.configure_mono(mono, root, env, cx);
            if let Some(mut settings) = settings {
                if settings.account.id == monocode_core::accounts::DEFAULT {
                    settings.account = view.settings.account.clone();
                }
                if let Some(profile) = account {
                    settings.account = profile;
                    let (id, provider) = (view.summary.id, view.summary.provider.clone());
                    if let Ok(db) = locked(&saved_store) {
                        let _ = db.configure_agent(id, &provider, &settings);
                    }
                }
                let config = view.settings.mono.take();
                let env = std::mem::take(&mut view.settings.environment);
                view.install_transfer(settings, None, cx);
                view.settings.mono = config;
                view.settings.environment = env;
            }
            view.load(cx);
        });
        // What is picked in a channel composer is the Mono's own choice from now on. What is
        // picked in a thread's reply composer is that thread's own.
        let mut subs = Vec::new();
        let source = key.0.clone();
        let slot = key.1;
        subs.push(cx.subscribe(
            &view,
            move |this, view, event: &crate::conversation::ChoiceChanged, cx| {
                if slot.is_channel() {
                    this.adopt_draft_choice(&source, &view, event.0, cx);
                } else {
                    this.adopt_reply_pick(&(source.clone(), slot), &view, cx);
                }
            },
        ));
        // A Threads Mono's composers offer its account in the model picker.
        let threads = self.is_threads(&key.0);
        view.update(cx, |view, cx| view.set_account_row(threads, cx));
        // A draft restored from the store missed the changes made to the Mono's values while it
        // was gone: it takes them once its saved settings are read (the read replaces what is
        // set before).
        // A new draft was made from the Mono's values as they were when it was asked for: when
        // they changed meanwhile it takes the current ones, as a restored channel draft does.
        let stale =
            !restored && self.roster.get(&key.0).map(|m| &m.chat_defaults) != Some(&snapshot);
        if threads {
            let channel_once = key.1.is_channel() && (restored || stale);
            let done = std::rc::Rc::new(std::cell::Cell::new(!channel_once));
            let reply_key = key.clone();
            subs.push(cx.observe(&view, move |this, view, cx| {
                if view.read(cx).needs_history_restore() {
                    return;
                }
                if !done.get() {
                    let defaults = this
                        .roster
                        .get(&reply_key.0)
                        .and_then(|m| m.chat_defaults.clone())
                        .unwrap_or_default();
                    // Only a draft that took the values is done: one that was not settled yet
                    // is asked again at its next change.
                    if this.apply_defaults_to_draft(&view, &defaults, cx) {
                        done.set(true);
                    }
                }
                // The catalog may load after the draft: a stored model it then shows to be
                // withdrawn is replaced on the draft by the one new threads will run.
                if reply_key.1.is_channel()
                    && let Some(d) = this
                        .roster
                        .get(&reply_key.0)
                        .and_then(|m| m.chat_defaults.clone())
                    && let (Some(kind), Some(stored)) = (
                        d.harness.as_deref().and_then(Kind::parse),
                        d.model.as_deref(),
                    )
                    && view.read(cx).mono_model().as_deref() == Some(stored)
                    && this
                        .threads_model_fallback(kind, stored, None, d.account.as_deref(), cx)
                        .is_some()
                {
                    this.apply_defaults_to_draft(&view, &d, cx);
                }
                if this.thread_ui.reply_pending.contains(&reply_key)
                    && this.apply_reply_target(&reply_key, &view, cx)
                {
                    this.thread_ui.reply_pending.remove(&reply_key);
                }
            }));
        }
        // The account a Mono that names none resolves to follows the folder's choice and the
        // default account: the channel composer shows the one a new thread will use.
        if threads
            && key.1.is_channel()
            && let Some(center) = crate::accounts::get(cx)
        {
            let channel_key = key.clone();
            // The account the Mono resolves to as of the last look: the book notifies for much
            // else (usage refreshes, edits), and only a change of this one moves the draft.
            let last: std::rc::Rc<std::cell::RefCell<Option<String>>> = Default::default();
            subs.push(cx.observe(&center, move |this, center, cx| {
                let Some(view) = this.thread_ui.drafts.get(&channel_key).cloned() else {
                    return;
                };
                let resolved = {
                    let view = view.read(cx);
                    center
                        .read(cx)
                        .selected(Kind::from_id(&view.summary.provider), &view.summary.cwd)
                        .id
                };
                if last.borrow().as_ref() == Some(&resolved) {
                    return;
                }
                let defaults = this
                    .roster
                    .get(&channel_key.0)
                    .and_then(|m| m.chat_defaults.clone())
                    .unwrap_or_default();
                // Remembered only once the draft took it: one that could not is asked again.
                if this.apply_defaults_to_draft(&view, &defaults, cx) {
                    *last.borrow_mut() = Some(resolved);
                }
            }));
        }
        self.thread_ui.draft_subs.insert(key.clone(), subs);
        self.thread_ui.drafts.insert(key, view);
        self.changed(cx);
    }
    /// Test support: forgets the drafts in memory, as a restart does (their sessions stay).
    #[cfg(any(test, feature = "test-support"))]
    pub fn forget_drafts_for_test(&mut self) {
        self.thread_ui.drafts.clear();
        self.thread_ui.draft_subs.clear();
        self.thread_ui.reply_shown.clear();
        self.thread_ui.reply_pending.clear();
    }
    /// Test support: the draft of a Mono at a place.
    #[cfg(any(test, feature = "test-support"))]
    pub fn draft_for_test(&self, mono: &str, slot: Slot) -> Option<Entity<Conversation>> {
        self.thread_ui.drafts.get(&(mono.to_owned(), slot)).cloned()
    }
    /// Test support: how many drafts and draft listeners are held.
    #[cfg(any(test, feature = "test-support"))]
    pub fn draft_counts_for_test(&self) -> (usize, usize) {
        (self.thread_ui.drafts.len(), self.thread_ui.draft_subs.len())
    }
    /// Test support: the model of the Mono's first draft.
    #[cfg(any(test, feature = "test-support"))]
    pub fn draft_model_for_test(&self, mono: &str, cx: &App) -> Option<String> {
        self.draft_views(mono).first()?.read(cx).mono_model()
    }
    /// The composers of a Mono that follow its values: the channel ones, and a reply composer
    /// whose thread has no pick of its own.
    pub(super) fn draft_views(&self, mono: &str) -> Vec<Entity<Conversation>> {
        self.thread_ui
            .drafts
            .iter()
            .filter(|((m, slot), _)| {
                m == mono
                    && (slot.is_channel()
                        || !self
                            .thread_ui
                            .reply_shown
                            .get(&(m.clone(), *slot))
                            .is_some_and(|thread| self.reply_pick(thread).is_some()))
            })
            .map(|(_, v)| v.clone())
            .collect()
    }

    /// A message from the channel's composer: it goes to the Mono's main channel session, and
    /// the agent answers it in the channel or opens a thread for it. The message is a chat row of
    /// the channel; its id comes back. The main session, when it is made now, starts with the
    /// model, effort and access the composer shows (6).
    pub fn submit_draft(
        &mut self,
        mono: &str,
        draft: MonoDraftSubmitted,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if !self.is_threads(mono) {
            return None;
        }
        // The channel's composer shows the Mono's values (what is picked there is the Mono's), so
        // a session made now starts with the Mono's values as they are now.
        let choice = self.mono_choice(mono, &draft);
        let main = self.ensure_main_row(mono, Some(choice), cx)?;
        let attachments = draft
            .attachments
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        let message = mono::new_id();
        self.enqueue_in(
            mono,
            Some(main),
            message.clone(),
            draft.text,
            attachments,
            false,
            cx,
        );
        Some(super::main_channel::chat_id_of(&message))
    }

    /// What a new session of a Threads Mono starts with: the Mono's own values as they are now,
    /// where a part is unset what `draft` shows.
    fn mono_choice(&self, mono: &str, draft: &MonoDraftSubmitted) -> threads::ChatChoice {
        let own = self
            .roster
            .get(mono)
            .and_then(|m| m.chat_defaults.clone())
            .unwrap_or_default();
        let same_harness = own.harness.as_deref().is_none_or(|h| h == draft.harness);
        let own_effort = self.threads_effort(mono);
        threads::ChatChoice {
            harness: draft.harness.clone(),
            model: own
                .model
                .filter(|_| same_harness)
                .or_else(|| draft.model.clone()),
            effort: own_effort
                .filter(|_| same_harness)
                .or_else(|| draft.effort.clone()),
            access: own.access.unwrap_or(draft.access),
            // Only an account that was chosen (in the settings or the composer, which writes it
            // to the Mono). The composer's own account is the one it resolved when it was made,
            // possibly before the accounts were read: a thread must resolve it as a Single
            // Mono's chat does, when it is created.
            account: own.account.filter(|_| same_harness),
        }
    }

    /// What was picked in the reply composer of `thread`, from memory (the picks are loaded
    /// once by `load_reply_picks`; drawing never reads the store).
    pub(super) fn reply_pick(&self, thread: &str) -> Option<threads::ChatChoice> {
        self.thread_ui.reply_picks.get(thread)?.clone()
    }

    /// Reads every stored pick on the background executor, once. A pick made or forgotten
    /// meanwhile wins over what the store held when the read started.
    pub(super) fn load_reply_picks(&mut self, cx: &mut Context<Self>) {
        if self.thread_ui.reply_picks_started {
            return;
        }
        self.thread_ui.reply_picks_started = true;
        let store = self.store.clone();
        let work = cx.background_executor().spawn(async move {
            // A pick made meanwhile is in memory, and wins over what is read here.
            let db = locked(&store).ok()?;
            db.settings_with_key_prefix(&reply_pick_setting("")).ok()
        });
        cx.spawn(async move |this, cx| {
            let stored = work.await;
            let _ = this.update(cx, |this, cx| {
                for (thread, text) in stored.unwrap_or_default() {
                    if let Some(choice) = parse_reply_pick(&text) {
                        this.thread_ui
                            .reply_picks
                            .entry(thread)
                            .or_insert(Some(choice));
                    }
                }
                this.thread_ui.reply_picks_loaded = true;
                this.changed(cx);
            });
        })
        .detach();
    }

    /// Test support: forgets the picks in memory and reads them from the store again, as a
    /// restart does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reload_reply_picks_for_test(&mut self, cx: &mut Context<Self>) {
        self.thread_ui.reply_picks.clear();
        self.thread_ui.reply_picks_started = false;
        self.thread_ui.reply_picks_loaded = false;
        self.load_reply_picks(cx);
    }
    /// Test support: writes a setting straight into the store.
    #[cfg(any(test, feature = "test-support"))]
    pub fn save_setting_for_test(&self, key: &str, value: &str) {
        if let Ok(db) = locked(&self.store) {
            let _ = db.save_setting(key, value);
        }
    }
    /// Test support: opens a thread's view as a routed message does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_thread_for_test(&mut self, mono: &str, thread: &str, cx: &mut Context<Self>) {
        self.open_thread(mono, threads::OpenThread::Thread(thread.to_owned()), cx);
    }
    /// Test support: the pick of a thread in memory and in the store.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reply_pick_for_test(
        &self,
        thread: &str,
    ) -> (Option<threads::ChatChoice>, Option<String>) {
        let stored = locked(&self.store)
            .ok()
            .and_then(|db| db.setting(&reply_pick_setting(thread)).ok().flatten());
        (self.reply_pick(thread), stored)
    }

    fn remember_reply_pick(
        &mut self,
        thread: &str,
        choice: threads::ChatChoice,
        cx: &mut Context<Self>,
    ) {
        let value = serde_json::json!({
            "harness": choice.harness,
            "model": choice.model,
            "effort": choice.effort,
            "access": choice.access,
            "account": choice.account,
        });
        self.push_thread_op(threads::ThreadOp::SetReplyPick {
            thread: thread.to_owned(),
            value: Some(value.to_string()),
        });
        self.thread_ui
            .reply_picks
            .insert(thread.to_owned(), Some(choice));
        self.flush_thread_ops(cx);
    }

    /// The thread has its session: its pick is not kept any more.
    pub(super) fn forget_reply_pick(&mut self, thread: &str, cx: &mut Context<Self>) {
        let known = self.thread_ui.reply_picks_loaded
            && self
                .thread_ui
                .reply_picks
                .get(thread)
                .is_none_or(|pick| pick.is_none());
        self.thread_ui.reply_picks.insert(thread.to_owned(), None);
        if known {
            return;
        }
        self.push_thread_op(threads::ThreadOp::SetReplyPick {
            thread: thread.to_owned(),
            value: None,
        });
        self.flush_thread_ops(cx);
    }

    /// A reply composer shows `thread`: it takes that thread's pick, or the Mono's values.
    pub fn show_reply_draft(
        &mut self,
        mono: &str,
        slot: Slot,
        thread: &str,
        cx: &mut Context<Self>,
    ) {
        let key = (mono.to_owned(), slot);
        self.thread_ui
            .reply_shown
            .insert(key.clone(), thread.to_owned());
        let Some(view) = self.thread_ui.drafts.get(&key).cloned() else {
            return;
        };
        if self.apply_reply_target(&key, &view, cx) {
            self.thread_ui.reply_pending.remove(&key);
        } else {
            self.thread_ui.reply_pending.insert(key);
        }
    }

    /// The values a reply composer should show: its thread's pick, else the Mono's.
    fn reply_target(
        &self,
        key: &(String, Slot),
        cx: &App,
    ) -> Option<monocode_core::mono::ChatDefaults> {
        let pick = self
            .thread_ui
            .reply_shown
            .get(key)
            .and_then(|thread| self.reply_pick(thread));
        match pick {
            Some(pick) => Some(pick.defaults()),
            None => {
                // An unset part of the Mono's values is what its channel composer resolves it to.
                let mut target = self
                    .roster
                    .get(&key.0)?
                    .chat_defaults
                    .clone()
                    .unwrap_or_default();
                let channel = [Slot::MainChannel, Slot::Floating]
                    .into_iter()
                    .find_map(|slot| self.thread_ui.drafts.get(&(key.0.clone(), slot)));
                if let Some(channel) = channel {
                    let now = channel.read(cx);
                    target
                        .harness
                        .get_or_insert_with(|| now.summary.provider.clone());
                    if target.model.is_none() {
                        target.model = now.mono_model();
                    }
                    target.access.get_or_insert(now.settings.access);
                    target
                        .account
                        .get_or_insert_with(|| now.settings.account.id.clone());
                }
                Some(target)
            }
        }
    }

    /// Moves a reply composer to its target. False when the composer could not take it now.
    fn apply_reply_target(
        &mut self,
        key: &(String, Slot),
        view: &Entity<Conversation>,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.reply_target(key, cx) {
            Some(target) => self.apply_defaults_to_draft(view, &target, cx),
            None => true,
        }
    }

    /// A change in a reply composer. When it differs from what the composer should show it is
    /// the user's pick for the thread it shows, kept for that thread alone.
    fn adopt_reply_pick(
        &mut self,
        key: &(String, Slot),
        view: &Entity<Conversation>,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.thread_ui.reply_shown.get(key).cloned() else {
            return;
        };
        if self.thread_ui.reply_pending.contains(key) {
            return;
        }
        let Some(target) = self.reply_target(key, cx) else {
            return;
        };
        let now = view.read(cx);
        if !now.mono_settled() || now.mono_account_switching() || now.needs_history_restore() {
            return;
        }
        // Without a pick of its own the target is the Mono's values, filled from its channel
        // composer: while that one is not settled the target is not either.
        if self.reply_pick(&thread).is_none()
            && self
                .thread_ui
                .drafts
                .iter()
                .filter(|((m, slot), _)| m == &key.0 && slot.is_channel())
                .any(|(_, v)| {
                    let v = v.read(cx);
                    !v.mono_settled() || v.mono_account_switching() || v.needs_history_restore()
                })
        {
            return;
        }
        // A pick is complete: a part the composer shows without having it set is filled from
        // what it shows, so the thread runs on what the composer showed.
        let current = threads::ChatChoice {
            harness: now.summary.provider.clone(),
            model: now.mono_shown_model(),
            effort: now.settings.effort.clone().or_else(|| Some("low".into())),
            access: now.settings.access,
            account: Some(now.settings.account.id.clone()),
        };
        // The composer takes an account only when the book has it: a Mono's other account is
        // not a part this composer could show, so it is not a difference either.
        let kind = Kind::from_id(&current.harness);
        let takes = |id: &String| {
            id == monocode_core::accounts::DEFAULT
                || crate::accounts::get(cx).is_some_and(|c| c.read(cx).book.exists(kind, id))
        };
        let same = target
            .harness
            .as_deref()
            .is_none_or(|h| h == current.harness)
            && target
                .model
                .as_ref()
                .is_none_or(|m| Some(m) == current.model.as_ref())
            && target.effort.as_deref().unwrap_or("low")
                == current.effort.as_deref().unwrap_or("low")
            && target.access.is_none_or(|a| a == current.access)
            && target
                .account
                .as_ref()
                .is_none_or(|a| !takes(a) || Some(a) == current.account.as_ref());
        if !same {
            self.remember_reply_pick(&thread, current, cx);
        }
    }

    /// The first reply to a report thread that has no session yet: it creates the session with
    /// what the composer shows.
    pub fn submit_reply_draft(
        &mut self,
        mono: &str,
        thread: &str,
        draft: MonoDraftSubmitted,
        cx: &mut Context<Self>,
    ) {
        // The choice makes the session of a thread that has none: a thread whose view is loaded
        // or loading already has its session, and nothing would take the choice.
        let pick = self.reply_pick(thread);
        if self.session_of_thread(thread).is_none() && !self.loading_chats.contains(thread) {
            // The thread's own pick, else the Mono's values as they are now.
            let choice = pick.unwrap_or_else(|| self.mono_choice(mono, &draft));
            self.threads.choices.insert(thread.to_owned(), choice);
        }
        let attachments = draft
            .attachments
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        self.enqueue_in(
            mono,
            Some(thread.to_owned()),
            mono::new_id(),
            draft.text,
            attachments,
            false,
            cx,
        );
    }

    /// The main window's channel of a Threads Mono.
    pub fn channel_panel(&mut self, mono: &str, cx: &mut Context<Self>) -> Entity<ChannelPanel> {
        if let Some(panel) = self.thread_ui.panels.get(mono) {
            return panel.clone();
        }
        self.ensure_channel(mono, cx);
        let owner = cx.entity();
        let id = mono.to_owned();
        let panel = cx.new(|cx| ChannelPanel::new(owner, id, Slot::MainChannel, cx));
        cx.subscribe(&panel, |this, _, request: &OpenThreadRequest, cx| {
            this.show_thread(&request.thread, request.scroll_to_row, cx);
        })
        .detach();
        self.thread_ui.panels.insert(mono.to_owned(), panel.clone());
        panel
    }

    /// The thread page opens on `thread` in the right panel (10.3): the route is set, the panel
    /// opens when it was closed and the thread's transcript loads (a report with no session has
    /// none yet).
    pub fn show_thread(
        &mut self,
        thread: &str,
        scroll_to_row: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(mono) = self.active.clone() else {
            return;
        };
        if !self.is_threads(&mono) {
            return;
        }
        // A plain chat message of the channel has no thread page.
        if self
            .thread_row(&mono, thread)
            .is_some_and(|row| row.source == ThreadSource::Chat)
        {
            return;
        }
        self.route = Some(Route::Thread(thread.to_owned()));
        self.thread_ui.scroll_to = scroll_to_row.map(|row| (thread.to_owned(), row));
        self.thread_ui
            .viewport
            .insert(thread.to_owned(), Surface::Main);
        self.load_thread_view(&mono, thread, cx);
        self.show_overview(cx);
        self.changed(cx);
    }

    /// Called by a page that shows `thread`: loads its view when it has a session and the view
    /// is not loaded (it was unloaded while no window showed it). Whatever route or panel led
    /// to the page, it gets its conversation; a failed load is not asked again by every draw.
    pub fn ensure_thread_view(&mut self, mono: &str, thread: &str, cx: &mut Context<Self>) {
        if self.session_of_thread(thread).is_some() {
            self.thread_ui.view_asked.remove(thread);
            return;
        }
        let Some(row) = self.thread_row(mono, thread) else {
            return;
        };
        if row.session_id.is_some() && self.thread_ui.view_asked.insert(thread.to_owned()) {
            self.open_thread(mono, threads::OpenThread::Thread(thread.to_owned()), cx);
        }
    }

    /// Loads the transcript of a thread that has a session (or is being made). A report with no
    /// session stays without one until its first reply. A row that is not in memory is read on
    /// the background executor first, so an event never waits for the database.
    pub(super) fn load_thread_view(&mut self, mono: &str, thread: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.thread_row(mono, thread) {
            self.load_thread_view_of(mono, thread, Some(row), cx);
            return;
        }
        let (store, ops) = (self.store.clone(), self.threads.ops.clone());
        let (mono, thread) = (mono.to_owned(), thread.to_owned());
        let id = thread.clone();
        let work = cx.background_executor().spawn(async move {
            let db = locked(&store).ok()?;
            threads::row_of_thread(&db, &ops, &id)
        });
        cx.spawn(async move |this, cx| {
            let row = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(row) = &row {
                    this.thread_ui.rows.insert(thread.clone(), row.clone());
                    this.changed(cx);
                }
                this.load_thread_view_of(&mono, &thread, row, cx);
            });
        })
        .detach();
    }

    fn load_thread_view_of(
        &mut self,
        mono: &str,
        thread: &str,
        row: Option<MonoThread>,
        cx: &mut Context<Self>,
    ) {
        let has_session = row
            .as_ref()
            .is_some_and(|row| row.session_id.is_some() || self.threads.fresh.contains_key(thread));
        if has_session {
            self.open_thread(mono, threads::OpenThread::Thread(thread.to_owned()), cx);
        } else if row.is_some_and(|row| row.unread) {
            // A report with no session has no transcript to read: opening it is reading it.
            self.mark_report_seen(mono, thread, cx);
        }
    }

    /// Esc or the close button of the main window's thread page: back to the Overview base.
    pub fn close_thread_page(&mut self, cx: &mut Context<Self>) {
        if matches!(self.route, Some(Route::Thread(_))) {
            self.route = None;
            self.changed(cx);
        }
    }

    /// The thread the main window's page shows.
    pub fn open_thread_id(&self) -> Option<String> {
        match &self.route {
            Some(Route::Thread(id))
                if self
                    .current()
                    .is_some_and(|m| m.chat_type == ChatType::Threads) =>
            {
                Some(id.clone())
            }
            _ => None,
        }
    }

    /// The thread `delta` places from `current` in the filtered list (T13).
    pub fn walk_thread(
        &mut self,
        mono: &str,
        current: &str,
        delta: i64,
        surface: Surface,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.adjacent_thread_from(mono, current, delta, surface, cx)
    }

    /// The first thread of a Mono that needs input (a dock click opens it, T16). It reads what
    /// is in memory only (the loaded channel rows, then the loaded threads): a thread that waits
    /// for an answer keeps its view loaded, and a click never waits for the database.
    pub fn first_needs_input_thread(&self, mono: &str) -> Option<String> {
        if let Some(row) = self.threads.channels.get(mono).and_then(|c| {
            c.loaded
                .iter()
                .find(|r| r.status == ThreadStatus::NeedsInput)
        }) {
            return Some(row.id.clone());
        }
        // Newest activity first, as the store pages it; a thread whose row is not in memory
        // comes last, the newer session first.
        let mut waiting: Vec<(&i64, &super::threads::LiveThread)> = self
            .threads
            .live
            .iter()
            .filter(|(session, live)| {
                live.mono == mono
                    && live.thread.is_some()
                    && self
                        .threads
                        .meta
                        .get(session)
                        .is_some_and(|meta| meta.status == ThreadStatus::NeedsInput)
            })
            .collect();
        waiting.sort_by_key(|(session, live)| {
            let activity = live
                .thread
                .as_deref()
                .and_then(|thread| self.thread_row(mono, thread))
                .map(|row| row.last_activity_at);
            (std::cmp::Reverse(activity), std::cmp::Reverse(**session))
        });
        waiting.first().and_then(|(_, live)| live.thread.clone())
    }

    /// A thread the user asked for through a search hit or a hotkey that waited for a page opens
    /// in the main window.
    pub(super) fn apply_pending_thread_route(&mut self, cx: &mut Context<Self>) {
        let Some(mono) = self.active.clone() else {
            return;
        };
        if let Some((thread, row)) = self.take_pending_thread_route(&mono) {
            self.show_thread(&thread, row, cx);
        }
    }

    /// The surface that draws a thread's conversation now: the last one that opened it, while
    /// it still shows it (the one-viewport rule, 10.4).
    pub fn thread_viewport(&self, thread: &str, from: Surface, cx: &App) -> Option<Surface> {
        // The surface that asks is drawing it, so its own window is not read (it is updating).
        let main = from == Surface::Main || self.open_thread_id().as_deref() == Some(thread);
        let floating = from == Surface::Floating || self.floating_shows_thread(thread, cx);
        match (main, floating) {
            (true, true) => self
                .thread_ui
                .viewport
                .get(thread)
                .copied()
                .or(Some(Surface::Main)),
            (true, false) => Some(Surface::Main),
            (false, true) => Some(Surface::Floating),
            (false, false) => None,
        }
    }
    /// Makes `surface` the one that draws the thread.
    pub fn claim_thread(&mut self, thread: &str, surface: Surface, cx: &mut Context<Self>) {
        self.thread_ui.viewport.insert(thread.to_owned(), surface);
        cx.notify();
    }

    /// Keeps the threads shown in a window loaded and read, and lets the others unload (14.6).
    pub(super) fn sync_shown_threads(&mut self, cx: &mut Context<Self>) {
        let mut shown: Vec<String> = self.open_thread_id().into_iter().collect();
        shown.extend(self.floating_threads(cx));
        shown.sort();
        shown.dedup();
        let stale: Vec<String> = self
            .thread_ui
            .pins
            .keys()
            .filter(|thread| !shown.contains(thread))
            .cloned()
            .collect();
        for thread in stale {
            if let Some(session) = self.thread_ui.pins.remove(&thread) {
                self.unpin_thread(session, cx);
            }
        }
        for thread in shown {
            let Some(session) = self.session_of_thread(&thread) else {
                continue;
            };
            if self.thread_ui.pins.get(&thread) != Some(&session) {
                self.thread_ui.pins.insert(thread, session);
                self.pin_thread(session, cx);
            }
        }
    }
}

// ---- The channel entity ----

/// What the list last showed, to splice the change instead of resetting it.
#[derive(Default)]
struct ListSync {
    len: usize,
    first: Option<String>,
    rev: u64,
    searching: bool,
}

pub struct ChannelPanel {
    owner: Entity<Monos>,
    mono: String,
    slot: Slot,
    list: ListState,
    synced: ListSync,
    search: Option<Entity<Input>>,
    from: Option<Choices<ChannelFrom>>,
    from_anchor: AnchorSlot,
    filter_anchor: AnchorSlot,
    filter_open: bool,
    composer: Option<Entity<MonoComposer>>,
    builds: Rc<Cell<usize>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OpenThreadRequest> for ChannelPanel {}

impl ChannelPanel {
    pub fn new(owner: Entity<Monos>, mono: String, slot: Slot, cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Bottom, px(400.));
        list.set_follow_mode(FollowMode::Tail);
        let mut subscriptions = vec![cx.observe(&owner, |_, _, cx| cx.notify())];
        let search = (slot.surface() == Surface::Main).then(|| {
            let input =
                cx.new(|cx| Input::field("Search threads", "Search threads", content(0.35), cx));
            subscriptions.push(cx.subscribe(&input, |this, input, _: &input::Changed, cx| {
                let text = input.read(cx).content.to_string();
                let mono = this.mono.clone();
                this.owner
                    .update(cx, |owner, cx| owner.set_channel_search(&mono, &text, cx));
            }));
            input
        });
        Self {
            owner,
            mono,
            slot,
            list,
            synced: ListSync::default(),
            search,
            from: None,
            from_anchor: AnchorSlot::default(),
            filter_anchor: AnchorSlot::default(),
            filter_open: false,
            composer: None,
            builds: Rc::new(Cell::new(0)),
            _subscriptions: subscriptions,
        }
    }

    /// The search box (the main window's channel only).
    pub fn search_input(&self) -> Option<&Entity<Input>> {
        self.search.as_ref()
    }
    /// Focuses the composer once it exists.
    pub fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(composer) = &self.composer {
            let conversation = composer.read(cx).conversation().clone();
            window.focus(&conversation.read(cx).input.focus_handle(cx), cx);
        }
    }
    /// The composer's backing conversation, once it is loaded.
    pub fn composer_conversation(&self, cx: &App) -> Option<Entity<Conversation>> {
        self.composer
            .as_ref()
            .map(|c| c.read(cx).conversation().clone())
    }
    /// How many rows the list built so far (the virtualization test counts them).
    #[cfg(any(test, feature = "test-support"))]
    pub fn builds(&self) -> usize {
        self.builds.get()
    }
    /// The visible items of the list, by index (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn scroll_to_top_for_test(&self) {
        self.list.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.),
        });
    }
    /// Scrolls the list to item `ix` and reads the item at its top (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn scroll_to_item_for_test(&self, ix: usize) {
        self.list.scroll_to(ListOffset {
            item_ix: ix,
            offset_in_item: px(0.),
        });
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn top_item_for_test(&self) -> usize {
        self.list.logical_scroll_top().item_ix
    }
    /// The chip labels with their counts, as drawn (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn chip_labels(&self, cx: &App) -> Vec<String> {
        self.chips(cx)
            .into_iter()
            .map(|(_, label, count)| match count {
                Some(n) => format!("{label} {n}"),
                None => label.to_owned(),
            })
            .collect()
    }

    fn chips(&self, cx: &App) -> Vec<(ChannelChip, &'static str, Option<u64>)> {
        let counts = self.owner.read(cx).channel_counts(&self.mono);
        vec![
            (ChannelChip::All, "All threads", None),
            (ChannelChip::Running, "Running", Some(counts.running)),
            (
                ChannelChip::NeedsInput,
                "Needs input",
                Some(counts.needs_input),
            ),
            (ChannelChip::Unread, "Unread", Some(counts.unread)),
        ]
    }

    fn from_label(from: ChannelFrom) -> &'static str {
        match from {
            ChannelFrom::All => "All",
            ChannelFrom::You => "You",
            ChannelFrom::Habit => "Habit",
            ChannelFrom::Heartbeat => "Heartbeat",
            ChannelFrom::Workflow => "Workflow",
            ChannelFrom::OtherMonos => "Other Monos",
        }
    }

    fn open_from(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.from.take() {
            open.close(window, cx);
            cx.notify();
            return;
        }
        let current = self.owner.read(cx).channel_filter(&self.mono).from;
        let choices = [
            ChannelFrom::All,
            ChannelFrom::You,
            ChannelFrom::Habit,
            ChannelFrom::Heartbeat,
            ChannelFrom::Workflow,
            ChannelFrom::OtherMonos,
        ]
        .into_iter()
        .map(|from| Choice {
            value: from,
            label: Self::from_label(from).into(),
            checked: from == current,
        })
        .collect::<Vec<_>>();
        let width = self
            .from_anchor
            .get()
            .map_or(170., |b| b.size.width.as_f32().max(150.));
        self.from = Some(Choices::open(
            "From",
            choices,
            width,
            window,
            cx,
            |this, event, window, cx| {
                if let Some(open) = this.from.take() {
                    open.close(window, cx);
                }
                if let ChoiceEvent::Picked(from) = event {
                    let mono = this.mono.clone();
                    this.owner
                        .update(cx, |owner, cx| owner.set_channel_from(&mono, from, cx));
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    /// The status chips as one segmented control (the style of the theme switch in Settings).
    fn chip_segments(&self, active: ChannelChip, cx: &mut Context<Self>) -> AnyElement {
        let ids = |chip: ChannelChip| match chip {
            ChannelChip::All => "all",
            ChannelChip::Running => "running",
            ChannelChip::NeedsInput => "needs-input",
            ChannelChip::Unread => "unread",
        };
        let chips = self.chips(cx);
        let texts: Vec<(&'static str, String)> = chips
            .iter()
            .map(|&(chip, label, count)| {
                let text = match count {
                    Some(n) => format!("{label} {n}"),
                    None => label.to_owned(),
                };
                (ids(chip), text)
            })
            .collect();
        let options: Vec<(&'static str, &str)> = texts
            .iter()
            .map(|(id, text)| (*id, text.as_str()))
            .collect();
        let value = ids(active);
        zptah_base::segmented::segmented(
            "channel",
            "chip",
            "Thread status",
            value,
            &options,
            cx,
            |this: &mut Self, option, cx| {
                let chip = match option {
                    "running" => ChannelChip::Running,
                    "needs-input" => ChannelChip::NeedsInput,
                    "unread" => ChannelChip::Unread,
                    _ => ChannelChip::All,
                };
                let mono = this.mono.clone();
                this.owner
                    .update(cx, |owner, cx| owner.set_channel_chip(&mono, chip, cx));
            },
        )
        .into_any_element()
    }

    fn origin_trigger(&self, from: ChannelFrom, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("channel-from")
            .debug_selector(|| "channel-from".into())
            .role(Role::Button)
            .aria_label("From")
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .py(px(4.))
            .rounded(px(12.))
            .text_size(px(12.))
            .cursor_pointer()
            .bg(hex(0x2a2b2d))
            .text_color(hex(0xdddddd))
            .child(self.from_anchor.probe())
            .child(format!("From: {}", Self::from_label(from)))
            .child(icon("chevron-down", 10.))
            .on_click(cx.listener(|this, _, window, cx| this.open_from(window, cx)))
            .into_any_element()
    }

    fn filter_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let filter = self.owner.read(cx).channel_filter(&self.mono);
        let chips = self.chip_segments(filter.chip, cx);
        let from = self.origin_trigger(filter.from, cx);
        if self.slot.surface() == Surface::Floating {
            return self.filter_button(chips, from, &filter, cx);
        }
        div()
            .id("channel-filter-bar")
            .debug_selector(|| "channel-filter-bar".into())
            .flex_shrink_0()
            .w_full()
            .flex()
            .justify_center()
            .pl(px(16.))
            // The Mono settings gear is drawn over the top-right corner: keep clear of it.
            .pr(px(FILTER_BAR_GEAR_CLEARANCE))
            .pt(px(10.))
            .pb(px(4.))
            .child(
                div()
                    .w_full()
                    .max_w(px(COLUMN))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(chips)
                    .child(from)
                    .when_some(self.search.clone(), |d, input| {
                        d.child(
                            div()
                                .debug_selector(|| "channel-search".into())
                                .ml_auto()
                                .w(px(200.))
                                .min_w(px(96.))
                                .flex_shrink(1.)
                                .px(px(10.))
                                .py(px(3.))
                                .rounded(px(7.))
                                .border_1()
                                .border_color(content(0.12))
                                .bg(content(0.04))
                                .child(input),
                        )
                    }),
            )
            .into_any_element()
    }

    /// The floating panel's small filter button: chips and From in a popover, no search box.
    fn filter_button(
        &mut self,
        chips: AnyElement,
        from: AnyElement,
        filter: &channel::ChannelFilter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = filter.chip != ChannelChip::All || filter.from != ChannelFrom::All;
        div()
            .id("channel-filter-row")
            .flex_shrink_0()
            .w_full()
            .flex()
            .justify_end()
            .px(px(10.))
            .pt(px(6.))
            .child(
                div().relative().child(self.filter_anchor.probe()).child(
                    icon_button("channel-filter-button", "Filter threads", "filter")
                        .debug_selector(|| "channel-filter-button".into())
                        .when(active, |d| d.bg(content(0.1)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.filter_open = !this.filter_open;
                            cx.notify();
                        })),
                ),
            )
            .when(self.filter_open, |d| {
                d.child(
                    popover(
                        "channel-filter-popover",
                        Anchor::Slot(self.filter_anchor.clone()),
                    )
                    .padding(8.)
                    .width(440.)
                    .on_dismiss({
                        let panel = cx.entity().downgrade();
                        move |_, cx| {
                            let _ = panel.update(cx, |this, cx| {
                                this.filter_open = false;
                                cx.notify();
                            });
                        }
                    })
                    .child(
                        div()
                            .debug_selector(|| "channel-filter-popover".into())
                            .flex()
                            .flex_wrap()
                            .gap(px(6.))
                            .child(chips)
                            .child(from),
                    ),
                )
            })
            .into_any_element()
    }

    /// Brings the list in step with the rows: prepends keep the scroll position, new rows at
    /// the bottom follow the tail, a changed row is measured again.
    fn sync_list(&mut self, cx: &App) {
        let owner = self.owner.read(cx);
        let len = owner.channel_len(&self.mono);
        let first = owner.channel_first_id(&self.mono);
        let rev = owner.channel_rev(&self.mono);
        let searching = owner.channel_filter(&self.mono).searching();
        let old = &self.synced;
        if old.len == len && old.first == first && old.rev == rev && old.searching == searching {
            return;
        }
        let reset = |list: &ListState| {
            list.reset(len);
            if searching {
                list.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                });
            }
        };
        if old.searching != searching || len == 0 || old.len == 0 {
            reset(&self.list);
        } else if old.first == first {
            if len > old.len {
                self.list.splice(old.len..old.len, len - old.len);
            } else if len < old.len {
                // Rows left the tail (a thread that no longer passes the chip): the scroll
                // position stays.
                self.list.splice(len..old.len, 0);
            }
            if old.rev != rev {
                self.list.remeasure();
            }
        } else if let Some(shift) = old
            .first
            .as_deref()
            .and_then(|id| owner.channel_index_of(&self.mono, id))
            .filter(|shift| *shift > 0 && shift + old.len <= len)
        {
            let top = self.list.logical_scroll_top();
            self.list.splice(0..0, shift);
            if !self.list.is_following_tail() {
                self.list.scroll_to(ListOffset {
                    item_ix: top.item_ix + shift,
                    offset_in_item: top.offset_in_item,
                });
            }
            self.list.remeasure();
        } else {
            reset(&self.list);
        }
        self.synced = ListSync {
            len,
            first,
            rev,
            searching,
        };
    }

    fn chat_act_callback(&self, cx: &mut Context<Self>) -> ChatActFn {
        let owner = self.owner.downgrade();
        let mono = self.mono.clone();
        let _ = cx;
        Rc::new(move |act, chat, _, cx| {
            let _ = owner.update(cx, |owner, cx| match act {
                ChatAct::Retry => owner.chat_retry(&mono, chat, cx),
                ChatAct::Dismiss => owner.chat_dismiss(&mono, chat, cx),
                ChatAct::OpenSession => owner.chat_open_session(&mono, cx),
            });
        })
    }

    fn open_callback(&self, cx: &mut Context<Self>) -> OpenFn {
        let panel = cx.entity().downgrade();
        Rc::new(move |thread, row, _, cx| {
            let _ = panel.update(cx, |_, cx| {
                cx.emit(OpenThreadRequest {
                    thread: thread.to_owned(),
                    scroll_to_row: row,
                })
            });
        })
    }

    fn body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (len, busy, filter, mono_look, selected) = {
            let owner = self.owner.read(cx);
            (
                owner.channel_len(&self.mono),
                owner.channel_busy(&self.mono),
                owner.channel_filter(&self.mono),
                owner
                    .roster
                    .get(&self.mono)
                    .map(|m| (m.clone(), m.mascot.clone(), m.color)),
                owner
                    .open_thread_id()
                    .filter(|_| self.slot.surface() == Surface::Main),
            )
        };
        let Some((mono, mascot, color)) = mono_look else {
            return div().into_any_element();
        };
        if len == 0 {
            let filtered = filter != channel::ChannelFilter::default();
            return if busy {
                div().flex_1().into_any_element()
            } else if filtered {
                div()
                    .debug_selector(|| "channel-empty".into())
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.))
                    .text_color(content(0.5))
                    .child("No threads")
                    .into_any_element()
            } else {
                div()
                    .debug_selector(|| "channel-greeting".into())
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::conversation::mono_greeting(&mono, "idle"))
                    .into_any_element()
            };
        }
        let owner = self.owner.clone();
        let id = self.mono.clone();
        let builds = self.builds.clone();
        let open = self.open_callback(cx);
        let act = self.chat_act_callback(cx);
        let query = filter.search.trim().to_owned();
        div()
            .id("channel-list")
            .debug_selector(|| "channel-list".into())
            .flex_1()
            .min_h_0()
            .child(
                list(self.list.clone(), move |ix, _, cx| {
                    builds.set(builds.get() + 1);
                    let (item, more, busy, searching, count) = {
                        let o = owner.read(cx);
                        (
                            o.channel_item(&id, ix),
                            o.channel_has_more(&id),
                            o.channel_busy(&id),
                            o.channel_filter(&id).searching(),
                            o.channel_len(&id),
                        )
                    };
                    let Some(item) = item else {
                        return div().into_any_element();
                    };
                    // The oldest post reached the viewport: the next older page is read. While
                    // searching, the last hit asks for the next page of hits.
                    if more && !busy {
                        let (load_older, load_hits) =
                            (!searching && ix == 0, searching && ix + 1 == count);
                        if load_older || load_hits {
                            let (owner, id) = (owner.clone(), id.clone());
                            cx.defer(move |cx| {
                                owner.update(cx, |o, cx| {
                                    if load_older {
                                        o.load_older_page(&id, cx);
                                    } else {
                                        let (text, next) = o
                                            .threads
                                            .channels
                                            .get(&id)
                                            .map(|c| (c.filter.search.clone(), c.hits_next))
                                            .unwrap_or_default();
                                        o.search_threads(&id, &text, next, cx);
                                    }
                                })
                            });
                        }
                    }
                    let now = monocode_core::time::now_ms();
                    let label = day_label(item.row.last_activity_at, now);
                    let separator = (!searching
                        && item
                            .above
                            .is_none_or(|above| day_label(above, now) != label))
                    .then_some(label);
                    post_element(
                        ix,
                        Post {
                            row: &item.row,
                            excerpt: item.excerpt.as_ref().map(|(t, at)| (t.as_str(), *at)),
                            query: &query,
                            selected: selected.as_deref() == Some(item.row.id.as_str()),
                            separator,
                            mascot: &mascot,
                            color,
                            thread_row: true,
                            open: Some(open.clone()),
                            act: Some(act.clone()),
                        },
                    )
                })
                .size_full(),
            )
            .into_any_element()
    }

    /// The main composer, once its backing conversation is loaded.
    fn composer_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.composer.is_none() {
            let (mono, slot) = (self.mono.clone(), self.slot);
            let draft = self
                .owner
                .update(cx, |owner, cx| owner.ensure_draft(&mono, slot, cx))?;
            let name = self.owner.read(cx).roster.get(&mono)?.label();
            let composer = cx.new(|cx| MonoComposer::new(draft, MonoComposerMode::Draft, name, cx));
            self._subscriptions.push(cx.subscribe(
                &composer,
                |this, _, event: &MonoDraftSubmitted, cx| {
                    let mono = this.mono.clone();
                    let event = event.clone();
                    this.owner.update(cx, |owner, cx| {
                        owner.submit_draft(&mono, event, cx);
                    });
                },
            ));
            self.composer = Some(composer);
        }
        let composer = self.composer.clone()?;
        Some(
            // Same 16 px side padding and 880 px column as the posts (mockup `.scroll` and
            // `.col`), so the composer's edges line up with the post cards. `COMPOSER_GAP` above it is
            // the space a Single chat keeps under its last row.
            div()
                .flex_shrink_0()
                .w_full()
                .flex()
                .justify_center()
                .px(px(16.))
                .pt(px(COMPOSER_GAP))
                .pb(px(8.))
                .child(
                    div()
                        .debug_selector(|| "channel-composer".into())
                        .w_full()
                        .max_w(px(COLUMN))
                        .child(composer),
                )
                .into_any_element(),
        )
    }
}

impl Render for ChannelPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_list(cx);
        let bar = self.filter_bar(cx);
        let body = self.body(cx);
        let composer = self.composer_view(cx);
        div()
            .id("mono-channel")
            .debug_selector(|| "mono-channel".into())
            .key_context(KEY_CONTEXT)
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &NextThread, _, cx| {
                if !this.walk(1, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &PreviousThread, _, cx| {
                if !this.walk(-1, cx) {
                    cx.propagate();
                }
            }))
            .child(bar)
            .child(body)
            .children(composer)
            .children(
                self.from
                    .as_ref()
                    .map(|open| open.popover(&self.from_anchor, 0, cx)),
            )
    }
}

impl ChannelPanel {
    /// `secondary-shift-]` and `[` in the main window's channel: the thread page walks from the
    /// thread it shows.
    /// False when there was nothing to walk to (the key then goes on to whoever binds it).
    fn walk(&mut self, delta: i64, cx: &mut Context<Self>) -> bool {
        let mono = self.mono.clone();
        let surface = self.slot.surface();
        let (next, waiting) = self.owner.update(cx, |owner, cx| {
            // The floating channel shows no thread: it has nothing to walk from.
            let current = owner.open_thread_id().filter(|_| surface == Surface::Main);
            let Some(current) = current else {
                return (None, false);
            };
            let next = owner.walk_thread(&mono, &current, delta, surface, cx);
            (
                next,
                owner.walk_waits_for_page(&mono, &current, delta, surface),
            )
        });
        match next {
            Some(thread) => {
                cx.emit(OpenThreadRequest {
                    thread,
                    scroll_to_row: None,
                });
                true
            }
            None => waiting,
        }
    }

    /// Whether the key of a walk is handled (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn walk_handled_for_test(&mut self, delta: i64, cx: &mut Context<Self>) -> bool {
        self.walk(delta, cx)
    }
}
