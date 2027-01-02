//! The tab book: what zptah knows about every tab it opened, beside the plain id.
//!
//! A tab is **leased** to one browse session, or **free** (its habit run ended; the next run of
//! the same Mono may take it). It leaves the book only when Ardia has no such tab any more or the
//! user took it over (pinned it, or moved it out of the zptah group): a close that Ardia refuses,
//! or that a page's own question holds up, keeps it here and is tried again later.
//!
//! Everything in this file that closes or reuses a tab by itself (limits, unused tabs, the clean
//! up after a restart) reads `tabs.list` first and works only on ids of the book. A tab the user
//! opened is never in it.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Tabs one conversation keeps open; above it the oldest idle one is closed.
pub const MAX_TABS: usize = 4;
/// Tabs all of zptah keeps open in one Ardia.
pub const MAX_ALL_TABS: usize = 12;
/// A free tab nobody took is closed after this long.
pub const FREE_MINUTES: u64 = 10;
/// The name of the tab group zptah's tabs are put in.
pub const GROUP_NAME: &str = "zptah";
/// Owner of the Slack sender's tab (see `slack::browser_send`).
pub const SLACK_OWNER: &str = "slack";
/// When a close that did not work is tried again, in minutes after each try.
const CLOSE_RETRY_MINUTES: [u64; 3] = [1, 5, 15];
/// How often the 15 s thread asks a closed Ardia whether it is back.
const RECONCILE_EVERY_MS: u64 = 60_000;
/// The most tabs Ardia holds for one session.
const MAX_HELD: usize = 32;

const MINUTE_MS: u64 = 60_000;

/// A close that did not work yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closing {
    pub tries: usize,
    pub next_ms: u64,
}

/// One tab zptah opened.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TabEntry {
    pub id: String,
    pub profile: String,
    /// The registrable domain it shows (the host for an address without one).
    pub site: String,
    /// The Mono it belongs to, or [`SLACK_OWNER`].
    pub owner: String,
    /// The name of that Mono, for the list a person asked for.
    pub label: String,
    pub session: String,
    pub conversation: Option<i64>,
    pub free: bool,
    pub opened_ms: u64,
    pub used_ms: u64,
    /// The page took a form or a secret from this conversation: never handed to another run and
    /// never taken back after a restart.
    pub sealed: bool,
    /// Its conversation ended while the tab could not be closed.
    pub ended: bool,
    /// The id of the zptah group it was put in, once known.
    pub group: Option<String>,
    /// It was put in the zptah group (the id may not be known yet).
    pub grouped: bool,
    pub closing: Option<Closing>,
    /// Seen in the Ardia that runs now. Not saved: after a restart every tab is looked at first.
    #[serde(skip)]
    pub confirmed: bool,
}

impl TabEntry {
    /// The conversation that opened it. This is saved, so it holds after a restart; the sessions
    /// are not.
    pub fn is_of(&self, mono: &str, conversation: i64) -> bool {
        self.owner == mono && self.conversation == Some(conversation)
    }
}

/// One row of `tabs.list`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabRow {
    pub id: String,
    pub url: String,
    pub title: String,
    pub profile: String,
    pub window: String,
    pub pinned: bool,
    pub group: Option<String>,
}

/// What a page of the book may be reused for.
#[derive(Clone, Copy, Debug)]
pub struct Wanted<'a> {
    pub owner: &'a str,
    pub label: &'a str,
    pub session: &'a str,
    pub conversation: i64,
    pub profile: &'a str,
    pub site: &'a str,
}

/// The site a tab is filed under: the registrable domain, or the host for IPs and `localhost`.
pub fn site_of(url: &str) -> String {
    crate::mono::browser::risk::signals::registrable_domain_of(url)
        .or_else(|| {
            url::Url::parse(url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_lowercase))
        })
        .unwrap_or_default()
}

/// What the tab file holds: the book, and every id (older files have only those).
pub(super) fn load(path: &std::path::Path) -> (BTreeSet<String>, BTreeMap<String, TabEntry>) {
    let saved = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_default();
    let ids: BTreeSet<String> = serde_json::from_value(saved["tabs"].clone()).unwrap_or_default();
    let book = saved["book"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| serde_json::from_value::<TabEntry>(row.clone()).ok())
        // An id that is only in the book was closed by an older app, which writes `tabs` alone.
        .filter(|e| ids.contains(&e.id))
        .map(|mut e| {
            // A close that did not work is tried again at the first look of the new run.
            e.ended |= e.closing.take().is_some();
            (e.id.clone(), e)
        })
        .collect();
    (ids, book)
}

/// Whether the saved session of a conversation still exists.
/// (`None`: the database could not be read now).
fn conversation_exists(database: Option<&std::path::Path>, conversation: i64) -> Option<bool> {
    let Some(database) = database else {
        return Some(false);
    };
    rusqlite::Connection::open_with_flags(database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|conn| {
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM native_sessions WHERE id=?1)",
                [conversation],
                |r| r.get::<_, bool>(0),
            )
        })
        .ok()
}

/// What [`Inner`] does with a tab that an earlier run left.
enum Left {
    /// Ardia has no such tab.
    Gone,
    /// The user pinned it or moved it out of the group.
    Users,
    TakeBack,
    Close,
    /// Not known now.
    Later,
}

impl Inner {
    /// The tab is not zptah's any more (closed, gone, or the user's now).
    pub(super) fn forget_tab(&mut self, id: &str) {
        for tabs in self.sessions.values_mut() {
            tabs.retain(|(t, _)| t != id);
        }
        self.sessions.retain(|_, tabs| !tabs.is_empty());
        self.book.remove(id);
        self.persisted.remove(id);
    }

    /// Out of its session, so no call uses it, but still zptah's to close.
    fn take_from_session(&mut self, id: &str) {
        for tabs in self.sessions.values_mut() {
            tabs.retain(|(t, _)| t != id);
        }
        self.sessions.retain(|_, tabs| !tabs.is_empty());
    }

    /// The app tab ids of popups (they live in `popups`, not in the book).
    fn popup_tabs(&self) -> HashSet<String> {
        self.popups
            .values()
            .flatten()
            .filter_map(|p| p.app_tab.clone())
            .collect()
    }

    /// Ids of an earlier run (or an earlier Ardia) nobody looked at yet.
    fn unconfirmed(&self) -> Vec<String> {
        let popups = self.popup_tabs();
        self.persisted
            .iter()
            .filter(|id| !popups.contains(*id))
            .filter(|id| {
                self.book
                    .get(*id)
                    .is_none_or(|e| !e.confirmed && e.closing.is_none())
            })
            .cloned()
            .collect()
    }

    /// Whether the turn that uses `session` is running.
    fn session_busy(&self, session: &str) -> bool {
        self.session_used
            .get(session)
            .is_some_and(|(_, turn)| self.busy.contains(turn))
    }

    fn note_close_failed(&mut self, id: &str, now: u64) {
        self.take_from_session(id);
        let entry = self.book.entry(id.to_owned()).or_insert_with(|| TabEntry {
            id: id.to_owned(),
            ..TabEntry::default()
        });
        let closing = entry.closing.get_or_insert_with(Closing::default);
        let wait = CLOSE_RETRY_MINUTES.get(closing.tries).copied();
        closing.tries += 1;
        closing.next_ms = wait.map_or(u64::MAX, |m| now.saturating_add(m * MINUTE_MS));
        if wait.is_none() {
            eprintln!("[ardia] a tab zptah opened can not be closed; it stays listed");
        }
    }
}

impl Controller {
    // ---- what is known about a tab ----

    /// The conversation and the Mono's name behind a tab, for the book and the list.
    pub fn describe_tab(&self, id: &str, label: &str, conversation: i64, url: &str) {
        let mut inner = self.lock();
        if let Some(entry) = inner.book.get_mut(id) {
            entry.label = label.to_owned();
            entry.conversation = Some(conversation);
            entry.site = site_of(url);
            save_tabs(&inner);
        }
    }
    /// A tab of the book shows `url` now.
    pub fn tab_shows(&self, id: &str, url: &str) {
        let now = self.now();
        let mut inner = self.lock();
        let Some(entry) = inner.book.get_mut(id) else {
            return;
        };
        let site = site_of(url);
        let moved = entry.site != site;
        // The file needs the time only to the minute.
        let stale = now.saturating_sub(entry.used_ms) >= MINUTE_MS;
        entry.used_ms = now;
        entry.site = site;
        if moved || stale {
            save_tabs(&inner);
        }
    }
    /// A form was sent from the tab, or a secret was typed in it.
    pub fn seal_tab(&self, id: &str) {
        let mut inner = self.lock();
        if let Some(entry) = inner.book.get_mut(id).filter(|e| !e.sealed) {
            entry.sealed = true;
            save_tabs(&inner);
        }
    }
    pub fn tab_entry(&self, id: &str) -> Option<TabEntry> {
        self.lock().book.get(id).cloned()
    }
    /// Every tab of the book, oldest first.
    pub fn book(&self) -> Vec<TabEntry> {
        let mut all: Vec<TabEntry> = self.lock().book.values().cloned().collect();
        all.sort_by(|a, b| (a.opened_ms, &a.id).cmp(&(b.opened_ms, &b.id)));
        all
    }
    /// Whether the turn that leased the tab is running.
    pub fn tab_busy(&self, id: &str) -> bool {
        let inner = self.lock();
        inner
            .book
            .get(id)
            .is_some_and(|e| !e.free && e.closing.is_none() && inner.session_busy(&e.session))
    }

    /// [`Self::tab_busy`] for a tab its session still holds. One that was given up
    /// ([`Self::close_later`]) is in no session, however busy its conversation is.
    fn works_in(&self, id: &str) -> bool {
        let held = {
            let inner = self.lock();
            let mut lists = inner.sessions.values();
            lists.any(|tabs| tabs.iter().any(|(tab, _)| tab == id))
        };
        held && self.tab_busy(id)
    }

    // ---- what Ardia shows ----

    /// `tabs.list`: every tab Ardia has (private ones and peeks left out).
    pub fn tab_rows(&self) -> Result<Vec<TabRow>, Failure> {
        let reply = self.cli.call("tabs.list", &json!({}))?;
        let rows = reply
            .as_array()
            .ok_or_else(|| Failure::Malformed("no list of tabs".into()))?;
        let text = |row: &Value, key: &str| row[key].as_str().unwrap_or("").to_owned();
        Ok(rows
            .iter()
            .map(|row| TabRow {
                id: text(row, "id"),
                url: text(row, "url"),
                title: text(row, "title"),
                profile: text(row, "profile"),
                window: text(row, "window"),
                pinned: !row["pinned"].is_null() && row["pinned"] != false,
                group: row["group"].as_str().map(str::to_owned),
            })
            .filter(|row| !row.id.is_empty())
            .collect())
    }

    /// The tab the user looks at now: the active tab of the focused window while Ardia is in
    /// front (or when that can not be told).
    pub fn viewed_tab(&self) -> Option<String> {
        if self.platform.is_active() == Some(false) {
            return None;
        }
        let windows = self.cli.call_without_params("windows").ok()?;
        crate::mono::browser::ardia::upstream::active_tab_id(&windows)
    }

    /// Reads `tabs.list` and lets go of what is not zptah's any more: a tab that is gone, and one
    /// the user pinned or moved out of the group. Called before zptah closes or reuses a tab by
    /// itself. `Err`: nothing is known, so nothing may be closed.
    pub fn let_go_of_users_tabs(&self) -> Result<Vec<TabRow>, Failure> {
        // Only what was known before the question is judged by the answer: a tab opened or grouped
        // while Ardia answered is not in it yet.
        let known: Vec<TabEntry> = {
            let inner = self.lock();
            let confirmed = inner.book.values().filter(|e| e.confirmed);
            confirmed.cloned().collect()
        };
        let rows = self.tab_rows().inspect_err(|failure| {
            if matches!(failure, Failure::Unreachable(_)) {
                self.lock().up = false;
            }
        })?;
        let mut inner = self.lock();
        let mut changed = false;
        for before in known {
            let id = before.id.clone();
            let row = rows.iter().find(|r| r.id == id);
            let Some(entry) = inner.book.get_mut(&id) else {
                continue;
            };
            let same_group = (entry.grouped, &entry.group) == (before.grouped, &before.group);
            match row {
                Some(row) if !same_group && !row.pinned => {}
                Some(row) if !users_now(entry, row) => {
                    if entry.grouped && entry.group.is_none() && row.group.is_some() {
                        entry.group = row.group.clone();
                        changed = true;
                    }
                }
                _ => {
                    inner.forget_tab(&id);
                    changed = true;
                }
            }
        }
        if changed {
            save_tabs(&inner);
        }
        Ok(rows)
    }

    // ---- closing ----

    /// Closes a tab and says what really happened: `Ok` only when Ardia has no such tab any more.
    pub(super) fn close_id(&self, id: &str) -> Result<(), Failure> {
        let still_open = |message: String| Failure::Refused {
            code: Some("still_open".into()),
            message,
            data: Box::new(Value::Null),
        };
        let refusal = match self.cli.tabs_close(id) {
            Ok(CloseReply::Closed) => return Ok(()),
            Ok(CloseReply::Asking) => still_open(
                "The page asks whether to leave it, so the tab is still open in Ardia.".into(),
            ),
            Err(refused @ Failure::Refused { .. }) => refused,
            Err(other) => {
                if matches!(other, Failure::Unreachable(_)) {
                    self.lock().up = false;
                }
                return Err(other);
            }
        };
        // Ardia refuses an unknown tab and one it did not close: only the list tells them apart.
        match self.tab_rows() {
            Ok(rows) if rows.iter().all(|r| r.id != id) => Ok(()),
            Ok(_) => Err(refusal),
            Err(Failure::Unreachable(why)) => {
                self.lock().up = false;
                Err(Failure::Unreachable(why))
            }
            Err(_) => Err(refusal),
        }
    }

    /// [`Self::close_id`] for a tab of the book, in any session or none. A tab that stays open
    /// stays in the book and is tried again.
    pub fn close_booked(&self, id: &str) -> Result<(), Failure> {
        let result = self.close_id(id);
        let now = self.now();
        let mut inner = self.lock();
        match &result {
            Ok(()) => inner.forget_tab(id),
            Err(Failure::Refused { .. }) => inner.note_close_failed(id, now),
            Err(_) => return result,
        }
        save_tabs(&inner);
        result
    }

    /// Closes a tab of `session` because its Mono or a check of its page wants it closed. Looks
    /// first: one the user pinned or moved out of the group is theirs and stays open
    /// ([`Failure::users_tab`]), and when that is not known nothing is closed.
    pub fn close_own(&self, session: &str, id: &str) -> Result<(), Failure> {
        let holds = || self.session_tabs(session).iter().any(|t| t == id);
        if !holds() {
            return Ok(());
        }
        let rows = self.let_go_of_users_tabs()?;
        let Some(row) = rows.iter().find(|r| r.id == id) else {
            // Gone already: closing it only takes it out of the book.
            return self.close_tab(session, id);
        };
        // From the row, not from the book: another look may have let go of it meanwhile.
        let theirs = row.pinned || self.tab_entry(id).is_none_or(|e| users_now(&e, row));
        self.let_go_if_users(row);
        if theirs {
            return Err(Failure::users_tab());
        }
        self.close_tab(session, id)
    }

    /// [`Self::close_own`] for a tab that must not stay: when it could not be closed now, or Ardia
    /// could not say whose it is, that is done at the next good look.
    pub fn close_own_or_later(&self, session: &str, id: &str) -> Result<(), Failure> {
        let result = self.close_own(session, id);
        if result
            .as_ref()
            .is_err_and(|failure| !failure.is_users_tab())
        {
            self.close_later(id);
        }
        result
    }

    /// An id of the tab file, with or without an entry.
    pub fn is_booked(&self, id: &str) -> bool {
        self.lock().persisted.contains(id)
    }

    /// Closes a tab of any Mono because the user asked for it. Its conversation finds the tab
    /// gone at its next call and opens another.
    pub fn close_shared(&self, id: &str) -> Result<(), Failure> {
        let _sweep = self.sweep_lock.lock().unwrap_or_else(|e| e.into_inner());
        let result = self.close_booked(id);
        if !matches!(result, Ok(()) | Err(Failure::Refused { .. })) {
            self.mark_ended(&[id.to_owned()]);
        }
        result
    }

    /// Closes a tab the user opened, only because they asked for it in the chat: the one caller
    /// is `upstream::owner_tabs`, which checks that. Never a tab of the book, and a refusal is
    /// not tried again.
    pub fn close_users_tab(&self, id: &str) -> Result<(), Failure> {
        self.close_id(id)
    }

    // ---- handing a tab on ----

    /// The habit run of `session` ended: its tabs are free for the next run of the same Mono. A
    /// tab that took a form or a secret is closed instead.
    pub fn free_session(&self, session: &str) {
        self.close_popups(session, None);
        let _ = self.cli.browse(session, &["close"], &[]);
        let now = self.now();
        let sealed: Vec<String> = {
            let mut inner = self.lock();
            let tabs = inner.sessions.remove(session).unwrap_or_default();
            let mut sealed = Vec::new();
            for (id, _) in tabs {
                match inner.book.get_mut(&id) {
                    Some(entry) if !entry.sealed => {
                        entry.free = true;
                        entry.used_ms = now;
                    }
                    Some(entry) => {
                        entry.ended = true;
                        sealed.push(id);
                    }
                    None => sealed.push(id),
                }
            }
            inner.session_used.remove(session);
            save_tabs(&inner);
            sealed
        };
        if !sealed.is_empty() {
            self.close_if_still_ours(&sealed);
        }
        self.release_hold(session);
    }

    /// Closes tabs of the book that are in no session any more, unless the user took one over.
    /// Those Ardia could not be asked about wait for the next good look.
    pub(super) fn close_if_still_ours(&self, ids: &[String]) {
        if self.let_go_of_users_tabs().is_err() {
            self.mark_ended(ids);
            return;
        }
        for id in ids {
            if !self.is_booked(id) {
                continue;
            }
            if let Err(Failure::Unreachable(_)) = self.close_booked(id) {
                self.mark_ended(std::slice::from_ref(id));
            }
        }
    }

    /// A close that got no answer is done at the next good look. A refused one has its retries.
    pub fn close_later(&self, id: &str) {
        if self.tab_entry(id).is_some_and(|e| e.closing.is_none()) {
            self.lock().take_from_session(id);
            self.mark_ended(&[id.to_owned()]);
        }
    }

    /// Their conversation is over but Ardia did not answer: closed at the next good look.
    pub(super) fn mark_ended(&self, ids: &[String]) {
        let mut inner = self.lock();
        for id in ids {
            if let Some(entry) = inner.book.get_mut(id) {
                entry.ended = true;
                entry.confirmed = false;
            }
        }
        inner.cleanup_due = true;
        save_tabs(&inner);
    }

    /// Leases a free tab of the same Mono, profile and site. `viewed`: the tab the user looks at,
    /// which is left alone.
    pub fn take_free(&self, want: &Wanted, viewed: Option<&str>) -> Option<String> {
        let now = self.now();
        let mut inner = self.lock();
        let id = inner
            .book
            .values()
            .filter(|e| {
                e.free
                    && e.confirmed
                    && !e.sealed
                    && !e.ended
                    && e.closing.is_none()
                    && e.owner == want.owner
                    && e.profile == want.profile
                    && e.site == want.site
                    && !want.site.is_empty()
                    && viewed != Some(e.id.as_str())
            })
            .max_by_key(|e| e.used_ms)
            .map(|e| e.id.clone())?;
        let entry = inner.book.get_mut(&id)?;
        entry.free = false;
        entry.session = want.session.to_owned();
        entry.conversation = Some(want.conversation);
        entry.label = want.label.to_owned();
        entry.used_ms = now;
        inner
            .session_monos
            .insert(want.session.to_owned(), want.owner.to_owned());
        inner
            .sessions
            .entry(want.session.to_owned())
            .or_default()
            .push((id.clone(), want.profile.to_owned()));
        save_tabs(&inner);
        Some(id)
    }

    /// The tabs of every session and every free one, with the popups.
    fn open_count(&self) -> usize {
        let inner = self.lock();
        let tabs = inner
            .book
            .values()
            .filter(|e| e.confirmed && e.closing.is_none())
            .count();
        tabs + inner.popups.values().map(Vec::len).sum::<usize>()
    }

    /// Before `session` opens one more tab: closes the oldest idle tab while the conversation has
    /// [`MAX_TABS`] or zptah has [`MAX_ALL_TABS`]. Never refuses: when no tab may be closed, the
    /// new one is opened anyway. `keep`: tabs that must stay (the current one, a popup's opener).
    /// Returns the tabs it closed, as the book had them.
    pub fn make_room(&self, session: &str, keep: &[String]) -> Vec<TabEntry> {
        let mine = || self.session_tabs(session).len() + self.session_popups(session, None).len();
        if mine() < MAX_TABS && self.open_count() < MAX_ALL_TABS {
            return Vec::new();
        }
        if self.let_go_of_users_tabs().is_err() {
            return Vec::new();
        }
        let viewed = self.viewed_tab();
        let mut closed = Vec::new();
        let mut tried: HashSet<String> = keep.iter().cloned().chain(viewed).collect();
        loop {
            let own = mine() >= MAX_TABS;
            if !own && self.open_count() < MAX_ALL_TABS {
                break;
            }
            let _sweep = self.sweep_lock.lock().unwrap_or_else(|e| e.into_inner());
            let Some(id) = self.claim_oldest_idle(own.then_some(session), session, &tried) else {
                if own && self.open_count() >= MAX_ALL_TABS {
                    // Nothing of this conversation may go; another idle tab still can.
                    if let Some(id) = self.claim_oldest_idle(None, session, &tried) {
                        tried.insert(id.clone());
                        let entry = self.tab_entry(&id);
                        match self.close_booked(&id) {
                            Ok(()) => closed.extend(entry),
                            Err(Failure::Refused { .. }) => {}
                            Err(_) => self.mark_ended(&[id]),
                        }
                    }
                }
                break;
            };
            tried.insert(id.clone());
            let entry = self.tab_entry(&id);
            match self.close_booked(&id) {
                Ok(()) => closed.extend(entry),
                Err(Failure::Refused { .. }) => {}
                Err(_) => {
                    self.mark_ended(&[id]);
                    break;
                }
            }
        }
        closed
    }

    /// The idle tab used longest ago, taken out of its session so no call starts in it. `only`:
    /// of this session alone. Free tabs go first; a tab of another session only while no turn
    /// uses it.
    fn claim_oldest_idle(
        &self,
        only: Option<&str>,
        mine: &str,
        skip: &HashSet<String>,
    ) -> Option<String> {
        let mut inner = self.lock();
        let openers: HashSet<&String> =
            inner.popups.values().flatten().map(|p| &p.opener).collect();
        let id = inner
            .book
            .values()
            .filter(|e| {
                e.confirmed
                    && e.closing.is_none()
                    && !skip.contains(&e.id)
                    && !openers.contains(&e.id)
                    && match only {
                        Some(session) => !e.free && e.session == session,
                        None => e.free || e.session == mine || !inner.session_busy(&e.session),
                    }
            })
            .min_by_key(|e| (!e.free, e.used_ms, e.opened_ms, e.id.clone()))
            .map(|e| e.id.clone())?;
        inner.take_from_session(&id);
        Some(id)
    }

    // ---- the look after a restart, and the clean up by time ----

    /// Tabs of an earlier run, or that Ardia restored: taken back when their conversation still
    /// exists and used them in the last hour, closed otherwise. One that Ardia does not list is
    /// forgotten: at once when `sure`, else only when it is missing twice (an Ardia that just
    /// started may still be restoring its windows). `false`: not done, look again later.
    pub(super) fn look_at_old_tabs(&self, sure: bool) -> bool {
        let (left, database) = {
            let mut inner = self.lock();
            if !inner.cleanup_due {
                return true;
            }
            inner.cleanup_due = false;
            (inner.unconfirmed(), inner.database.clone())
        };
        if left.is_empty() {
            return true;
        }
        let Ok(rows) = self.tab_rows() else {
            self.lock().cleanup_due = true;
            return false;
        };
        let viewed = self.viewed_tab();
        let now = self.now();
        let mut done = true;
        for id in left {
            let entry = self.lock().book.get(&id).cloned();
            let row = rows.iter().find(|r| r.id == id);
            match judge(entry.as_ref(), row, database.as_deref(), now) {
                Left::Gone => {
                    let mut inner = self.lock();
                    if sure || !inner.missing.insert(id.clone()) {
                        inner.missing.remove(&id);
                        inner.forget_tab(&id);
                        save_tabs(&inner);
                    } else {
                        done = false;
                    }
                }
                Left::Users => {
                    let mut inner = self.lock();
                    inner.forget_tab(&id);
                    save_tabs(&inner);
                }
                Left::TakeBack => self.take_back(&id),
                Left::Later => done = false,
                // The user looks at it right now: later.
                Left::Close if viewed.as_deref() == Some(id.as_str()) => done = false,
                // A Mono went on working in it after a close that got no answer: later.
                Left::Close if self.works_in(&id) => done = false,
                Left::Close => {
                    if let Err(failure) = self.close_booked(&id) {
                        if !matches!(failure, Failure::Refused { .. }) {
                            self.lock().cleanup_due = true;
                            return false;
                        }
                    }
                }
            }
        }
        if !done {
            self.lock().cleanup_due = true;
        }
        done
    }

    /// The conversation asks for its tabs: those of an earlier run that nobody looked at yet are
    /// taken back now, instead of at the next look ([`Self::look_at_old_tabs`]). One that took a
    /// form or a secret is not worked in again, but stays the conversation's to close.
    pub fn take_back_conversation(&self, mono: &str, conversation: i64, session: &str) {
        let left: Vec<TabEntry> = {
            let inner = self.lock();
            let all = inner.book.values();
            all.filter(|e| e.is_of(mono, conversation) && !e.confirmed)
                .cloned()
                .collect()
        };
        if left.is_empty() {
            return;
        }
        let Ok(rows) = self.tab_rows() else { return };
        for entry in left {
            let Some(row) = rows.iter().find(|r| r.id == entry.id) else {
                continue;
            };
            if users_now(&entry, row) {
                let mut inner = self.lock();
                inner.forget_tab(&entry.id);
                save_tabs(&inner);
                continue;
            }
            if entry.free || entry.sealed || entry.ended || entry.closing.is_some() {
                continue;
            }
            if let Some(entry) = self.lock().book.get_mut(&entry.id) {
                entry.session = session.to_owned();
            }
            self.take_back(&entry.id);
        }
    }

    /// Forgets the tab when the user pinned it or moved it out of the group. Nobody may have looked
    /// at it since a restart.
    pub fn let_go_if_users(&self, row: &TabRow) {
        let mut inner = self.lock();
        if inner.book.get(&row.id).is_some_and(|e| users_now(e, row)) {
            inner.forget_tab(&row.id);
            save_tabs(&inner);
        }
    }

    /// The conversation was deleted: what the book still has of it is closed at the next look, and
    /// a later conversation that gets its number does not own it. Free tabs are the Mono's.
    pub fn conversation_gone(&self, conversation: i64) {
        let ids: Vec<String> = {
            let inner = self.lock();
            let all = inner.book.values();
            all.filter(|e| e.conversation == Some(conversation) && !e.free)
                .map(|e| e.id.clone())
                .collect()
        };
        if !ids.is_empty() {
            self.mark_ended(&ids);
            let mut inner = self.lock();
            for id in &ids {
                if let Some(entry) = inner.book.get_mut(id) {
                    entry.conversation = None;
                }
            }
            save_tabs(&inner);
        }
    }

    fn take_back(&self, id: &str) {
        let mut inner = self.lock();
        let Some(entry) = inner.book.get_mut(id) else {
            return;
        };
        entry.confirmed = true;
        let entry = entry.clone();
        if entry.free {
            return;
        }
        let turn = format!("{}:{}", entry.owner, entry.conversation.unwrap_or_default());
        inner
            .session_used
            .entry(entry.session.clone())
            .or_insert((entry.used_ms, turn));
        inner
            .session_monos
            .insert(entry.session.clone(), entry.owner.clone());
        let tabs = inner.sessions.entry(entry.session).or_default();
        if !tabs.iter().any(|(t, _)| t == id) {
            tabs.push((id.to_owned(), entry.profile));
        }
    }

    /// The 15 s thread: looks at the tabs of an earlier run as soon as Ardia answers (asked at
    /// most once a minute, never started), tries refused closes again and closes free tabs nobody
    /// took.
    pub fn book_tick(&self) {
        self.reconcile_tick();
        let now = self.now();
        let (retry, expired) = {
            let inner = self.lock();
            if !inner.up || inner.quitting {
                return;
            }
            let retry: Vec<String> = inner
                .book
                .values()
                .filter(|e| e.closing.as_ref().is_some_and(|c| c.next_ms <= now))
                .map(|e| e.id.clone())
                .collect();
            let expired = inner.book.values().any(|e| is_expired(e, now));
            (retry, expired)
        };
        if (retry.is_empty() && !expired) || self.let_go_of_users_tabs().is_err() {
            return;
        }
        for id in retry {
            // The user kept it, and made it theirs.
            if !self.is_booked(&id) {
                continue;
            }
            if let Err(Failure::Unreachable(_)) = self.close_booked(&id) {
                return;
            }
        }
        if !expired {
            return;
        }
        let viewed = self.viewed_tab();
        loop {
            let _sweep = self.sweep_lock.lock().unwrap_or_else(|e| e.into_inner());
            // Chosen under the lock: a run may just have taken it.
            let next = {
                let mut inner = self.lock();
                let id = inner
                    .book
                    .values()
                    .find(|e| is_expired(e, now) && viewed.as_deref() != Some(e.id.as_str()))
                    .map(|e| e.id.clone());
                if let Some(entry) = id.as_ref().and_then(|id| inner.book.get_mut(id)) {
                    entry.ended = true;
                }
                id
            };
            let Some(id) = next else { return };
            if let Err(failure) = self.close_booked(&id) {
                if !matches!(failure, Failure::Refused { .. }) {
                    self.mark_ended(&[id]);
                    return;
                }
            }
        }
    }

    fn reconcile_tick(&self) {
        let now = self.now();
        {
            let mut inner = self.lock();
            if inner.quitting || !inner.cleanup_due || inner.unconfirmed().is_empty() {
                return;
            }
            if now < inner.reconcile_from_ms {
                return;
            }
            inner.reconcile_from_ms = now.saturating_add(RECONCILE_EVERY_MS);
        }
        if self.cli.runner().executable().is_none() {
            return;
        }
        // A launch or a live check runs: it looks at the tabs itself.
        let Ok(_one) = self.launch_lock.try_lock() else {
            return;
        };
        match self.hello_within(HEALTH_TIMEOUT) {
            Ok(info) if info.protocol >= MIN_PROTOCOL => {
                self.mark_running();
                self.look_at_old_tabs(false);
            }
            _ => {}
        }
    }

    /// The saved sessions of the app, to tell whether a conversation still exists.
    pub fn set_database(&self, database: PathBuf) {
        self.lock().database = Some(database);
    }

    // ---- the one hold ----

    /// The name zptah holds its tabs under. Ardia allows four holding sessions at once, so all of
    /// zptah uses one.
    pub fn hold_session(&self) -> String {
        let instance = self.instance();
        if instance.is_empty() {
            "zptah-hold".into()
        } else {
            format!("zptah-{instance}-hold")
        }
    }

    /// Keeps the tabs of `session` awake, with those of every other session in use (a hold
    /// replaces the one before). Returns the tabs Ardia no longer has; they are forgotten.
    pub fn hold_tabs(&self, session: &str) -> Result<Vec<String>, Failure> {
        let _one = self.hold_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.lock().unheld.remove(session);
        let mut tabs = self.held_of(session);
        if tabs.is_empty() {
            return Ok(Vec::new());
        }
        tabs.extend(self.held_besides(session));
        self.send_hold(&tabs)
    }

    /// `session` no longer needs its tabs awake (Stop, or its end): the others stay held.
    pub fn release_hold(&self, session: &str) {
        let _one = self.hold_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.lock().unheld.insert(session.to_owned());
        let tabs = self.held_besides(session);
        if tabs.is_empty() {
            let _ = self.cli.call(
                "tabs.release",
                &session_params(&self.hold_session(), json!({})),
            );
        } else {
            let _ = self.send_hold(&tabs);
        }
    }

    /// The tabs of `session`, with the popups Ardia lists as tabs.
    fn held_of(&self, session: &str) -> Vec<String> {
        let mut tabs = self.session_tabs(session);
        let popups = self.session_popups(session, None);
        tabs.extend(popups.into_iter().filter_map(|p| p.app_tab));
        tabs
    }

    fn held_besides(&self, session: &str) -> Vec<String> {
        let now = self.now();
        let others: Vec<String> = {
            let inner = self.lock();
            inner
                .session_used
                .iter()
                .filter(|(name, (used, turn))| {
                    name.as_str() != session
                        && !inner.unheld.contains(*name)
                        && (now.saturating_sub(*used) < HOLD_SECONDS * 1000
                            || inner.busy.contains(turn))
                })
                .map(|(name, _)| name.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        };
        others.iter().flat_map(|s| self.held_of(s)).collect()
    }

    fn send_hold(&self, tabs: &[String]) -> Result<Vec<String>, Failure> {
        let mut seen = HashSet::new();
        let tabs: Vec<&String> = tabs
            .iter()
            .filter(|t| seen.insert(t.as_str()))
            .take(MAX_HELD)
            .collect();
        let params = session_params(
            &self.hold_session(),
            json!({"tabs": tabs, "seconds": HOLD_SECONDS}),
        );
        let reply = self.cli.call("tabs.hold", &params)?;
        let gone: Vec<String> = reply["gone"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if !gone.is_empty() {
            let mut inner = self.lock();
            for id in &gone {
                inner.forget_tab(id);
            }
            save_tabs(&inner);
        }
        Ok(gone)
    }

    // ---- the group ----

    /// Puts a new tab into the collapsed group "zptah" of its window and profile. A failure
    /// leaves it ungrouped: the group is only a label.
    pub fn group_tab(&self, id: &str, profile: &str) {
        let apply = |op: Value| {
            self.cli
                .call("apply", &json!({"ops": [op]}))
                .ok()
                .filter(|reply| reply["ok"] == true)
        };
        let moved = self
            .group_beside(id)
            .filter(|group| {
                apply(json!({"op": "tab.move", "tabs": [id], "group": group})).is_some()
            })
            .map(Some)
            .or_else(|| {
                // Ardia looks a name up in the tab's own window.
                apply(json!({
                    "op": "tab.move", "tabs": [id], "group": {"name": GROUP_NAME},
                    "profile": profile
                }))
                .map(|reply| group_of(&reply))
            })
            .or_else(|| {
                apply(json!({
                    "op": "group.create", "tabs": [id], "name": GROUP_NAME,
                    "color": "neutral", "collapsed": true, "pinned": false
                }))
                .map(|reply| group_of(&reply))
            });
        let Some(group) = moved else { return };
        let mut inner = self.lock();
        if let Some(group) = &group {
            inner.groups.insert(group.clone());
        }
        if let Some(entry) = inner.book.get_mut(id) {
            entry.grouped = true;
            entry.group = group;
            save_tabs(&inner);
        }
    }

    /// The group zptah made in the window and profile of this tab. Moving a tab to a group of
    /// another window would take the tab there.
    fn group_beside(&self, id: &str) -> Option<String> {
        let mut ours = {
            let inner = self.lock();
            let saved = inner.book.values().filter_map(|e| e.group.clone());
            saved.collect::<HashSet<String>>()
        };
        ours.extend(self.lock().groups.iter().cloned());
        if ours.is_empty() {
            return None;
        }
        let rows = self.tab_rows().ok()?;
        let tab = rows.iter().find(|r| r.id == id)?;
        rows.iter()
            .filter(|r| r.window == tab.window && r.profile == tab.profile)
            .filter_map(|r| r.group.clone())
            .find(|group| ours.contains(group))
    }
}

fn group_of(reply: &Value) -> Option<String> {
    reply["results"][0]["group"].as_str().map(str::to_owned)
}

/// The user made the tab their own: pinned it, or moved it out of the zptah group.
fn users_now(entry: &TabEntry, row: &TabRow) -> bool {
    let moved = match &entry.group {
        Some(group) => row.group.as_ref() != Some(group),
        None => entry.grouped && row.group.is_none(),
    };
    row.pinned || moved
}

fn is_expired(entry: &TabEntry, now: u64) -> bool {
    entry.free
        && entry.confirmed
        && entry.closing.is_none()
        && now.saturating_sub(entry.used_ms) >= FREE_MINUTES * MINUTE_MS
}

fn judge(
    entry: Option<&TabEntry>,
    row: Option<&TabRow>,
    database: Option<&std::path::Path>,
    now: u64,
) -> Left {
    let Some(row) = row else { return Left::Gone };
    if row.pinned {
        return Left::Users;
    }
    // A file of an older app: nothing is known but that zptah opened it.
    let Some(entry) = entry else {
        return Left::Close;
    };
    if users_now(entry, row) {
        return Left::Users;
    }
    let unused = now.saturating_sub(entry.used_ms);
    let limit = if entry.free {
        FREE_MINUTES
    } else {
        STALE_SESSION_MINUTES
    };
    if entry.ended || entry.sealed || unused >= limit * MINUTE_MS {
        return Left::Close;
    }
    if entry.free || entry.owner == SLACK_OWNER {
        return Left::TakeBack;
    }
    match entry.conversation.map(|c| conversation_exists(database, c)) {
        Some(Some(true)) => Left::TakeBack,
        Some(None) => Left::Later,
        Some(Some(false)) | None => Left::Close,
    }
}
