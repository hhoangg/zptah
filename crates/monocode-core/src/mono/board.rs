//! A Mono's task board: the work state it tracks (a PR waiting for CI, a decision the user owes
//! it), apart from Today, which is the user's own list, and apart from memory, which keeps
//! facts. Items are closed when the work is done and never copied into memory.
//!
//! Storage is event-sourced (see `store/mono_board.rs`): an item's identity row never changes,
//! every change is an appended [`Event`], and the state the app reads is a cache rebuilt by
//! folding the events in order ([`fold`]). Only the user deletes an item, and a delete is an
//! event too.
//!
//! A Mono reaches its board through `board.*` app actions ([`handle`]); the user through the
//! Mono panel's "Mono tasks" tab and the PWA ([`user_action`]). Both go through the same rules.
use crate::store::Store;
use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// The most characters of a title.
pub const MAX_TITLE: usize = 300;
/// The most characters of one note.
pub const MAX_NOTE: usize = 2000;
/// The most characters of `waitingOn`.
pub const MAX_WAITING_ON: usize = 200;
/// The most links of one item, and the most characters of one.
pub const MAX_LINKS: usize = 10;
pub const MAX_LINK: usize = 500;
/// The most open items one Mono may hold: a board that grows past this is sprawl, not state.
pub const MAX_OPEN: usize = 200;
/// The most bytes of the `<board>` block in a Mono's context.
pub const SECTION_MAX_BYTES: usize = 1536;
/// The most todo items the `<board>` block lists.
pub const SECTION_MAX_TODO: usize = 10;
/// The notes an item shows in `board.list` and the app, newest last.
pub const LISTED_NOTES: usize = 5;
/// `waitingOn` naming the user: the item waits for the user's decision and is pinned to the top.
pub const WAITING_ON_USER: &str = "user";

const NOT_FOUND: &str = "Board item not found";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Todo,
    Doing,
    Waiting,
    Done,
    Dropped,
}

impl State {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "todo" => Self::Todo,
            "doing" => Self::Doing,
            "waiting" => Self::Waiting,
            "done" => Self::Done,
            "dropped" => Self::Dropped,
            _ => return None,
        })
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Doing => "doing",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Dropped => "dropped",
        }
    }
    pub fn open(self) -> bool {
        !matches!(self, Self::Done | Self::Dropped)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    High,
    #[default]
    Normal,
    Low,
}

impl Priority {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "high" => Self::High,
            "normal" => Self::Normal,
            "low" => Self::Low,
            _ => return None,
        })
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Normal => "normal",
            Self::Low => "low",
        }
    }
    fn rank(self) -> u8 {
        match self {
            Self::High => 0,
            Self::Normal => 1,
            Self::Low => 2,
        }
    }
}

/// Who made a change. The Mono's chat, one of its habit runs (a heartbeat included), or the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    #[default]
    Mono,
    Habit,
    User,
}

/// One change to an item. Text fields set to `""` and `links: []` clear them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    #[serde(rename_all = "camelCase")]
    Created {
        title: String,
        state: State,
        priority: Priority,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        waiting_on: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        check_at: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        links: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        today_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Edited {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<State>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        priority: Option<Priority>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        waiting_on: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        check_at: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        links: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        today_id: Option<String>,
    },
    Noted {
        body: String,
    },
    /// Only the user deletes; the item leaves every list but its events stay.
    Deleted,
}

/// An appended change: never updated, never removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub task_id: String,
    pub mono_id: String,
    pub at: u64,
    pub by: By,
    pub change: Change,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub at: u64,
    pub by: By,
    pub body: String,
}

/// An item as the events made it: the cached state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub mono_id: String,
    pub title: String,
    pub state: State,
    pub priority: Priority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_at: Option<String>,
    #[serde(default)]
    pub links: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub today_id: Option<String>,
    #[serde(default)]
    pub notes: Vec<Note>,
    pub created_at: u64,
    pub created_by: By,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<u64>,
    #[serde(default)]
    pub deleted: bool,
}

impl Item {
    pub fn open(&self) -> bool {
        !self.deleted && self.state.open()
    }
    /// Open and waiting for the user's decision: pinned to the top of the board.
    pub fn needs_user(&self) -> bool {
        self.open()
            && self
                .waiting_on
                .as_deref()
                .is_some_and(|w| w.trim().eq_ignore_ascii_case(WAITING_ON_USER))
    }
    /// Whether `check_at` has passed at `today` (`YYYY-MM-DD`) / `now` (`YYYY-MM-DDTHH:MM`).
    pub fn check_due(&self, now: &str) -> bool {
        self.open() && self.check_at.as_deref().is_some_and(|at| at <= now)
    }
    /// The sort key of a board: pinned, doing, waiting, todo, then closed newest first.
    fn order(&self) -> (u8, u8, i128, String) {
        let lane = if !self.open() {
            4
        } else if self.needs_user() {
            0
        } else {
            match self.state {
                State::Doing => 1,
                State::Waiting => 2,
                _ => 3,
            }
        };
        let when = if self.open() {
            self.created_at as i128
        } else {
            -(self.closed_at.unwrap_or(self.updated_at) as i128)
        };
        (lane, self.priority.rank(), when, self.id.clone())
    }
}

/// Puts items in board order: waiting for the user first, then doing, waiting, todo (each by
/// priority, oldest first), then closed ones, newest first.
pub fn sort(items: &mut [Item]) {
    items.sort_by_key(Item::order);
}

/// Applies one event to the item it belongs to. `None` before the item was created.
pub fn apply(item: Option<Item>, event: &Event) -> Option<Item> {
    let mut item = match (&event.change, item) {
        (
            Change::Created {
                title,
                state,
                priority,
                waiting_on,
                check_at,
                links,
                today_id,
            },
            _,
        ) => {
            return Some(Item {
                id: event.task_id.clone(),
                mono_id: event.mono_id.clone(),
                title: title.clone(),
                state: *state,
                priority: *priority,
                waiting_on: waiting_on.clone(),
                check_at: check_at.clone(),
                links: links.clone(),
                today_id: today_id.clone(),
                notes: Vec::new(),
                created_at: event.at,
                created_by: event.by,
                updated_at: event.at,
                closed_at: (!state.open()).then_some(event.at),
                deleted: false,
            });
        }
        (_, None) => return None,
        (_, Some(item)) => item,
    };
    item.updated_at = event.at;
    match &event.change {
        Change::Created { .. } => unreachable!(),
        Change::Edited {
            title,
            state,
            priority,
            waiting_on,
            check_at,
            links,
            today_id,
        } => {
            if let Some(title) = title {
                item.title = title.clone();
            }
            if let Some(state) = state {
                if state.open() {
                    item.closed_at = None;
                } else if item.state.open() {
                    item.closed_at = Some(event.at);
                }
                item.state = *state;
            }
            if let Some(priority) = priority {
                item.priority = *priority;
            }
            let clear = |value: &Option<String>, field: &mut Option<String>| {
                if let Some(value) = value {
                    *field = (!value.is_empty()).then(|| value.clone());
                }
            };
            clear(waiting_on, &mut item.waiting_on);
            clear(check_at, &mut item.check_at);
            clear(today_id, &mut item.today_id);
            if let Some(links) = links {
                item.links = links.clone();
            }
        }
        Change::Noted { body } => item.notes.push(Note {
            at: event.at,
            by: event.by,
            body: body.clone(),
        }),
        Change::Deleted => item.deleted = true,
    }
    Some(item)
}

/// Rebuilds an item from its events, in the order they were appended.
pub fn fold<'a>(events: impl IntoIterator<Item = &'a Event>) -> Option<Item> {
    events.into_iter().fold(None, apply)
}

/// The `<board>` part of a Mono's context block, led by a blank line; empty when nothing is
/// open. Lists what waits for the user, what is in progress, what waits (with its check time)
/// and the top todo items, capped at [`SECTION_MAX_BYTES`]. It is built from the board alone,
/// with no clock in it, so it changes only when the board does and the hash-gated re-send stays
/// quiet on ordinary turns.
pub fn section(items: &[Item]) -> String {
    let mut open: Vec<Item> = items.iter().filter(|i| i.open()).cloned().collect();
    if open.is_empty() {
        return String::new();
    }
    sort(&mut open);
    let head = "\n\n<board>\nYour task board: work you track, not memory. The user sees and edits it; a note marked (user) is theirs. Keep it current with board.update and board.done.";
    let tail = "\n</board>";
    let mut body = String::new();
    let mut todo = 0;
    let mut left = 0;
    for item in &open {
        if item.state == State::Todo && !item.needs_user() {
            todo += 1;
            if todo > SECTION_MAX_TODO {
                left += 1;
                continue;
            }
        }
        let line = section_line(item);
        if head.len() + body.len() + line.len() + tail.len() + 40 > SECTION_MAX_BYTES {
            left += 1;
            continue;
        }
        body.push_str(&line);
    }
    if left > 0 {
        body.push_str(&format!("\n({left} more: board.list)"));
    }
    format!("{head}{body}{tail}")
}

fn section_line(item: &Item) -> String {
    let lane = if item.needs_user() {
        "waiting for the user".to_owned()
    } else {
        match (item.state, item.waiting_on.as_deref()) {
            (State::Waiting, Some(on)) => format!("waiting on {}", clip(on, 60)),
            (state, _) => state.as_str().to_owned(),
        }
    };
    let check = item
        .check_at
        .as_deref()
        .map(|at| format!(" · check {at}"))
        .unwrap_or_default();
    let priority = if item.priority == Priority::High {
        " · high"
    } else {
        ""
    };
    let note = item
        .notes
        .iter()
        .rev()
        .find(|n| n.by == By::User)
        .map(|n| format!(" · note (user): {}", clip(&n.body, 120)))
        .unwrap_or_default();
    format!(
        "\n- {} [{lane}{check}{priority}] {}{note}",
        item.id,
        clip(&item.title, 140)
    )
}

fn clip(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let mut cut: String = line.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// A fresh item id: short, so a Mono can quote it.
pub fn new_id() -> String {
    format!("t{:010x}", rand::random::<u64>() & 0xff_ffff_ffff)
}

/// The fields of a `board.*` action, for `mono::api::validate`.
pub fn fields(action: &str) -> Option<&'static str> {
    Some(match action {
        "board.list" => "state all limit",
        "board.add" => "title state priority waitingOn checkAt links todayId note",
        "board.update" => "id title state priority waitingOn checkAt links todayId note",
        "board.done" => "id note",
        _ => return None,
    })
}

/// The most closed items the app and the PWA show.
pub const SHOWN_CLOSED: usize = 50;

/// The board as the user's app and the PWA show it: every open item, then the newest closed
/// ones, in board order.
pub fn user_view(store: &Store, mono_id: &str, now: u64) -> Result<Value, String> {
    let mut items = store.mono_board_items(mono_id, true)?;
    sort(&mut items);
    let open = items.iter().filter(|i| i.open()).count();
    let now = local_minute(now);
    let shown: Vec<Value> = items
        .iter()
        .take(open + SHOWN_CLOSED)
        .map(|item| listed(item, &now))
        .collect();
    Ok(json!({ "items": shown, "open": open, "closed": items.len() - open }))
}

/// Who calls a `board.*` action: the Mono, and whether this is one of its habit runs (or its
/// heartbeat), which may add and update items but never drop them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub mono_id: String,
    pub in_run: bool,
}

impl Caller {
    fn by(&self) -> By {
        if self.in_run {
            By::Habit
        } else {
            By::Mono
        }
    }
}

/// Runs a `board.*` action for a Mono. Blocking: call it off the UI thread.
pub fn handle(
    store: &Store,
    caller: &Caller,
    action: &str,
    input: &Value,
    now: u64,
) -> Result<Value, String> {
    let allowed = fields(action).ok_or("Unknown board action")?;
    let input = input.as_object().ok_or("Input must be an object")?;
    if let Some(key) = input
        .keys()
        .find(|k| !allowed.split_whitespace().any(|f| f == k.as_str()))
    {
        return Err(format!("{action} does not take {key}"));
    }
    let by = caller.by();
    match action {
        "board.list" => {
            let all = match input.get("all") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(all)) => *all,
                Some(_) => return Err("all must be true or false".into()),
            };
            let state = optional_text(input, "state", 16)?
                .map(|s| State::parse(&s).ok_or(STATE_ERROR))
                .transpose()?;
            let limit = match input.get("limit") {
                None | Some(Value::Null) => 50,
                Some(value) => value
                    .as_u64()
                    .filter(|n| (1..=200).contains(n))
                    .ok_or("limit must be 1 to 200")? as usize,
            };
            let mut items =
                store.mono_board_items(&caller.mono_id, all || state.is_some_and(|s| !s.open()))?;
            if let Some(state) = state {
                items.retain(|i| i.state == state);
            }
            sort(&mut items);
            let total = items.len();
            let now_text = local_minute(now);
            let items: Vec<Value> = items
                .iter()
                .take(limit)
                .map(|item| listed(item, &now_text))
                .collect();
            Ok(json!({
                "items": items,
                "total": total,
                "notice": "Notes marked by user are the user's words to you. The board is work state: close items when done and never copy them into memory.",
            }))
        }
        "board.add" => {
            let title = required_title(input)?;
            let waiting_on = optional_text(input, "waitingOn", MAX_WAITING_ON)?;
            let state = match optional_text(input, "state", 16)? {
                Some(state) => State::parse(&state).ok_or(STATE_ERROR)?,
                None if waiting_on.is_some() => State::Waiting,
                None => State::Todo,
            };
            if !state.open() {
                return Err("board.add makes an open item: state is todo, doing or waiting".into());
            }
            let open = store
                .mono_board_items(&caller.mono_id, false)?
                .into_iter()
                .filter(Item::open)
                .count();
            if open >= MAX_OPEN {
                return Err(format!(
                    "The board already holds {MAX_OPEN} open items: close or drop finished ones first"
                ));
            }
            let change = Change::Created {
                title,
                state,
                priority: priority(input)?.unwrap_or_default(),
                waiting_on,
                check_at: check_at(input)?,
                links: links(input)?.unwrap_or_default(),
                today_id: optional_text(input, "todayId", 200)?,
            };
            let id = new_id();
            let mut item = store.mono_board_append(&event(&id, caller, by, now, change))?;
            if let Some(body) = note(input)? {
                item = store.mono_board_append(&event(
                    &id,
                    caller,
                    by,
                    now,
                    Change::Noted { body },
                ))?;
            }
            Ok(json!({ "item": listed(&item, &local_minute(now)) }))
        }
        "board.update" | "board.done" => {
            let item = owned(store, caller, input)?;
            let state = if action == "board.done" {
                Some(State::Done)
            } else {
                optional_text(input, "state", 16)?
                    .map(|s| State::parse(&s).ok_or(STATE_ERROR))
                    .transpose()?
            };
            if state == Some(State::Dropped) && caller.in_run {
                return Err("A habit run or heartbeat cannot drop board items: mark it done, or leave it for the Mono's chat".into());
            }
            let change = if action == "board.done" {
                Change::Edited {
                    title: None,
                    state,
                    priority: None,
                    waiting_on: None,
                    check_at: None,
                    links: None,
                    today_id: None,
                }
            } else {
                Change::Edited {
                    title: optional_text(input, "title", MAX_TITLE)?
                        .map(|t| {
                            if t.is_empty() {
                                Err("title cannot be empty")
                            } else {
                                Ok(t)
                            }
                        })
                        .transpose()?,
                    state,
                    priority: priority(input)?,
                    waiting_on: clearable_text(input, "waitingOn", MAX_WAITING_ON)?,
                    check_at: clearable_check_at(input)?,
                    links: links(input)?,
                    today_id: clearable_text(input, "todayId", 200)?,
                }
            };
            let note = note(input)?;
            let mut item = item;
            if change != empty_edit() {
                item = store.mono_board_append(&event(&item.id, caller, by, now, change))?;
            }
            if let Some(body) = note {
                item = store.mono_board_append(&event(
                    &item.id,
                    caller,
                    by,
                    now,
                    Change::Noted { body },
                ))?;
            }
            Ok(json!({ "item": listed(&item, &local_minute(now)) }))
        }
        _ => Err("Unknown board action".into()),
    }
}

/// What the user does to an item from the Mono panel or the PWA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserAction {
    Done,
    Reopen,
    Delete,
    Priority(Priority),
    Note(String),
}

impl UserAction {
    /// Parses the PWA's `{action, priority?, body?}`.
    pub fn from_input(input: &Map<String, Value>) -> Result<Self, String> {
        let action = input
            .get("action")
            .and_then(Value::as_str)
            .ok_or("action must be done, reopen, delete, priority or note")?;
        Ok(match action {
            "done" => Self::Done,
            "reopen" => Self::Reopen,
            "delete" => Self::Delete,
            "priority" => Self::Priority(
                input
                    .get("priority")
                    .and_then(Value::as_str)
                    .and_then(Priority::parse)
                    .ok_or("priority must be high, normal or low")?,
            ),
            "note" => Self::Note(
                input
                    .get("body")
                    .and_then(Value::as_str)
                    .ok_or("body must be text")?
                    .to_owned(),
            ),
            _ => return Err("action must be done, reopen, delete, priority or note".into()),
        })
    }
}

/// Applies the user's change to one of `mono_id`'s items and returns the new state. The user
/// may do anything to an item, including delete it; a note is the user's words to the Mono.
pub fn user_action(
    store: &Store,
    mono_id: &str,
    id: &str,
    action: UserAction,
    now: u64,
) -> Result<Item, String> {
    let item = store
        .mono_board_item(id)?
        .filter(|i| i.mono_id == mono_id && !i.deleted)
        .ok_or(NOT_FOUND)?;
    let edit = |state: Option<State>, priority: Option<Priority>| Change::Edited {
        title: None,
        state,
        priority,
        waiting_on: None,
        check_at: None,
        links: None,
        today_id: None,
    };
    let change = match action {
        UserAction::Done => edit(Some(State::Done), None),
        UserAction::Reopen => {
            if item.state.open() {
                return Ok(item);
            }
            edit(Some(State::Todo), None)
        }
        UserAction::Delete => Change::Deleted,
        UserAction::Priority(priority) => edit(None, Some(priority)),
        UserAction::Note(body) => Change::Noted {
            body: note_text(&body)?.ok_or("A note needs text")?,
        },
    };
    store.mono_board_append(&Event {
        task_id: item.id,
        mono_id: mono_id.to_owned(),
        at: now,
        by: By::User,
        change,
    })
}

const STATE_ERROR: &str = "state must be todo, doing, waiting, done or dropped";

fn empty_edit() -> Change {
    Change::Edited {
        title: None,
        state: None,
        priority: None,
        waiting_on: None,
        check_at: None,
        links: None,
        today_id: None,
    }
}

fn event(id: &str, caller: &Caller, by: By, at: u64, change: Change) -> Event {
    Event {
        task_id: id.to_owned(),
        mono_id: caller.mono_id.clone(),
        at,
        by,
        change,
    }
}

/// The caller's own, undeleted item named by `id`. Another Mono's item reads as not found.
fn owned(store: &Store, caller: &Caller, input: &Map<String, Value>) -> Result<Item, String> {
    let id = input
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= 64)
        .ok_or("id must be a board item id")?;
    store
        .mono_board_item(id)?
        .filter(|i| i.mono_id == caller.mono_id && !i.deleted)
        .ok_or_else(|| NOT_FOUND.to_owned())
}

/// An item as `board.list`, the other actions and the PWA's `mono.board` return it. `now` is
/// [`local_minute`], for `checkDue`.
pub fn listed(item: &Item, now: &str) -> Value {
    let notes = &item.notes[item.notes.len().saturating_sub(LISTED_NOTES)..];
    json!({
        "id": item.id,
        "title": item.title,
        "state": item.state,
        "priority": item.priority,
        "waitingOn": item.waiting_on,
        "checkAt": item.check_at,
        "checkDue": item.check_due(now),
        "needsUser": item.needs_user(),
        "links": item.links,
        "todayId": item.today_id,
        "notes": notes,
        "createdAt": item.created_at,
        "createdBy": item.created_by,
        "updatedAt": item.updated_at,
        "closedAt": item.closed_at,
    })
}

/// Local time as `YYYY-MM-DDTHH:MM`, which compares as text with every `checkAt` form.
pub fn local_minute(now: u64) -> String {
    chrono::DateTime::from_timestamp_millis(now as i64)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%dT%H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// Strips control and invisible characters, masks secrets and joins whitespace.
fn clean(text: &str) -> String {
    super::memory::redact(text)
        .chars()
        .filter(|c| !super::api::is_format_char(*c) || *c == '\n')
        .collect::<String>()
}

fn one_line(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn required_title(input: &Map<String, Value>) -> Result<String, String> {
    optional_text(input, "title", MAX_TITLE)?
        .filter(|t| !t.is_empty())
        .ok_or_else(|| format!("title must be 1 to {MAX_TITLE} characters"))
}

/// A one-line text field: absent or null is `None`; an empty string is `Some("")`.
fn optional_text(
    input: &Map<String, Value>,
    key: &str,
    max: usize,
) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let text = one_line(text);
            if text.chars().count() > max {
                return Err(format!("{key} must be at most {max} characters"));
            }
            Ok(Some(text))
        }
        Some(_) => Err(format!("{key} must be text")),
    }
}

/// Like [`optional_text`], but null clears the field (`Some("")`).
fn clearable_text(
    input: &Map<String, Value>,
    key: &str,
    max: usize,
) -> Result<Option<String>, String> {
    match input.get(key) {
        Some(Value::Null) => Ok(Some(String::new())),
        _ => optional_text(input, key, max),
    }
}

fn priority(input: &Map<String, Value>) -> Result<Option<Priority>, String> {
    optional_text(input, "priority", 16)?
        .map(|p| Priority::parse(&p).ok_or("priority must be high, normal or low"))
        .transpose()
        .map_err(str::to_owned)
}

/// `checkAt`: a date (`2026-12-14`) or a local time (`2026-12-14T09:30`), kept as text so it
/// compares in order and never depends on the clock.
pub fn parse_check_at(text: &str) -> Result<String, String> {
    let text = text.trim();
    if NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok() {
        return Ok(text.to_owned());
    }
    for format in ["%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M"] {
        if let Ok(at) = NaiveDateTime::parse_from_str(text, format) {
            return Ok(at.format("%Y-%m-%dT%H:%M").to_string());
        }
    }
    Err("checkAt must be a date like 2026-12-14 or a local time like 2026-12-14T09:30".into())
}

fn check_at(input: &Map<String, Value>) -> Result<Option<String>, String> {
    optional_text(input, "checkAt", 32)?
        .filter(|t| !t.is_empty())
        .map(|t| parse_check_at(&t))
        .transpose()
}

fn clearable_check_at(input: &Map<String, Value>) -> Result<Option<String>, String> {
    match clearable_text(input, "checkAt", 32)? {
        Some(text) if text.is_empty() => Ok(Some(String::new())),
        Some(text) => parse_check_at(&text).map(Some),
        None => Ok(None),
    }
}

fn links(input: &Map<String, Value>) -> Result<Option<Vec<String>>, String> {
    match input.get("links") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(Vec::new())),
        Some(Value::Array(values)) => {
            if values.len() > MAX_LINKS {
                return Err(format!("links takes at most {MAX_LINKS} entries"));
            }
            values
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(one_line)
                        .filter(|l| !l.is_empty() && l.chars().count() <= MAX_LINK)
                        .ok_or_else(|| {
                            format!("each link must be 1 to {MAX_LINK} characters of text")
                        })
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Some)
        }
        Some(_) => Err("links must be a list of text".into()),
    }
}

fn note_text(body: &str) -> Result<Option<String>, String> {
    let body = clean(body).trim().to_owned();
    if body.chars().count() > MAX_NOTE {
        return Err(format!("A note must be at most {MAX_NOTE} characters"));
    }
    Ok((!body.is_empty()).then_some(body))
}

fn note(input: &Map<String, Value>) -> Result<Option<String>, String> {
    match input.get("note") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(body)) => note_text(body),
        Some(_) => Err("note must be text".into()),
    }
}

#[cfg(test)]
mod tests;
