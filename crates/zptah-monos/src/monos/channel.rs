//! The data behind a Threads Mono's channel (spec 10.1, 10.2, 14): the filter, the loaded pages,
//! the search hits and the walk to the next or previous thread. No UI lives here. Every read of
//! `mono_threads` or of the search cache runs on the background executor; a result is applied in
//! the main-thread continuation only when its generation is still current.
use super::*;
use monocode_core::mono::threads::{
    self as store, HitPage, MonoThread, ThreadCounts, ThreadCursor, ThreadFilter, ThreadHit,
    ThreadSource, ThreadStatus,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// How many searches got as far as the store (tests count the ones a newer keystroke skipped).
#[cfg(any(test, feature = "test-support"))]
pub static SEARCH_RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The status chips above the channel (one active).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChannelChip {
    #[default]
    All,
    Running,
    NeedsInput,
    Unread,
}

/// The "From" dropdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChannelFrom {
    #[default]
    All,
    You,
    Habit,
    Heartbeat,
    Workflow,
    OtherMonos,
}

/// Chip, From and search text of one Mono's channel. Kept in memory per Mono.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelFilter {
    pub chip: ChannelChip,
    pub from: ChannelFrom,
    pub search: String,
}
impl ChannelFilter {
    /// The chip and From as the keyset query reads them (the search text is not part of it).
    pub fn thread_filter(&self) -> ThreadFilter {
        ThreadFilter {
            status: match self.chip {
                ChannelChip::Running => Some(ThreadStatus::Running),
                ChannelChip::NeedsInput => Some(ThreadStatus::NeedsInput),
                ChannelChip::All | ChannelChip::Unread => None,
            },
            unread_only: self.chip == ChannelChip::Unread,
            source: match self.from {
                ChannelFrom::All => None,
                ChannelFrom::You => Some(ThreadSource::You),
                ChannelFrom::Habit => Some(ThreadSource::Habit),
                ChannelFrom::Heartbeat => Some(ThreadSource::Heartbeat),
                ChannelFrom::Workflow => Some(ThreadSource::Workflow),
                ChannelFrom::OtherMonos => Some(ThreadSource::Mono),
            },
        }
    }
    /// Whether the channel shows search hits instead of pages.
    pub fn searching(&self) -> bool {
        !self.search.trim().is_empty()
    }
}

/// What one Mono's channel has in memory.
#[derive(Default)]
pub struct ChannelState {
    pub filter: ChannelFilter,
    /// The loaded pages, newest first, as the store returns them.
    pub loaded: Vec<MonoThread>,
    /// Where the next older page starts.
    pub next: Option<ThreadCursor>,
    /// No older page exists.
    pub exhausted: bool,
    /// A page read is running.
    pub loading: bool,
    /// The search hits, best match first, while the filter has search text.
    pub hits: Vec<ThreadHit>,
    /// Where the next page of hits starts.
    pub hits_next: Option<usize>,
    pub hits_exhausted: bool,
    pub searching: bool,
    /// Newer or changed threads exist that the loaded pages do not hold (a live change of a
    /// thread that is not loaded): reload the first page to see them.
    pub dirty: bool,
    /// The first page was asked for once (a state made only to hold a pending route has not).
    pub started: bool,
    /// The thread page the UI should show next, set by a search hit or a hotkey.
    pub pending_route: Option<(String, Option<usize>)>,
    /// A walk to the next or previous thread that waits for a page: (current, delta).
    walk: Option<(String, i64)>,
    /// Bumped by every change of what the channel shows (rows, hits, filter); the list view
    /// measures its rows again when it changes.
    pub rev: u64,
    /// Bumped by every change of the filter; a read that finds another number is discarded.
    generation: u64,
    cancel: Option<Arc<AtomicBool>>,
}

/// Where a walk over a list of thread ids ends up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Walk {
    Found(String),
    /// Past the first id: an older page may hold it.
    PastStart,
    /// Past the last id.
    PastEnd,
    /// `current` is not in the list.
    Missing,
}

/// The id `delta` places from `current` in `ids`.
pub fn walk(ids: &[String], current: &str, delta: i64) -> Walk {
    let Some(at) = ids.iter().position(|id| id == current) else {
        return Walk::Missing;
    };
    let to = at as i64 + delta;
    if to < 0 {
        Walk::PastStart
    } else if to as usize >= ids.len() {
        Walk::PastEnd
    } else {
        Walk::Found(ids[to as usize].clone())
    }
}

/// How the one place a row sits in the newest-first order of a page: before the first row that
/// is older, or that is as old with a larger id (the order of `store::page`).
fn position_of(rows: &[MonoThread], row: &MonoThread) -> usize {
    rows.iter()
        .position(|other| {
            other.last_activity_at < row.last_activity_at
                || (other.last_activity_at == row.last_activity_at && other.id > row.id)
        })
        .unwrap_or(rows.len())
}

/// Opens the connection of the store without keeping the store locked while it is read.
fn connection(db: &Database) -> Result<store::Connection, String> {
    let (conn, database) = {
        let guard = locked(db)?;
        store::open_at(&guard).ok_or("This store has no thread index.")?
    };
    store::ensure_schema_once(&conn, database)?;
    Ok(conn)
}

impl Monos {
    fn channel_mut(&mut self, mono: &str) -> &mut ChannelState {
        self.threads.channels.entry(mono.to_owned()).or_default()
    }

    /// The Mono's channel filter (the default one before any change).
    pub fn channel_filter(&self, mono: &str) -> ChannelFilter {
        self.threads
            .channels
            .get(mono)
            .map(|c| c.filter.clone())
            .unwrap_or_default()
    }
    /// The chip counts, from the cached counts (14.3), never from a scan of the loaded rows.
    pub fn channel_counts(&self, mono: &str) -> ThreadCounts {
        self.thread_counts(mono)
    }
    /// The loaded threads in display order: the oldest at the top, the newest at the bottom.
    pub fn channel_rows(&self, mono: &str) -> Vec<MonoThread> {
        self.threads
            .channels
            .get(mono)
            .map(|c| c.loaded.iter().rev().cloned().collect())
            .unwrap_or_default()
    }
    /// The search hits, best match first. Empty unless the filter has search text.
    pub fn channel_hits(&self, mono: &str) -> Vec<ThreadHit> {
        self.threads
            .channels
            .get(mono)
            .map(|c| c.hits.clone())
            .unwrap_or_default()
    }
    /// Whether an older page (or a next page of hits) may exist.
    pub fn channel_has_more(&self, mono: &str) -> bool {
        self.threads.channels.get(mono).is_some_and(|c| {
            if c.filter.searching() {
                !c.hits_exhausted
            } else {
                !c.exhausted
            }
        })
    }
    /// Whether a read is running for the channel.
    pub fn channel_busy(&self, mono: &str) -> bool {
        self.threads
            .channels
            .get(mono)
            .is_some_and(|c| c.loading || c.searching)
    }

    /// Test support: puts `rows` (any order) in the channel as the loaded pages, with no older
    /// page behind them, as a Mono with that many threads would have after reading them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_channel_rows_for_test(
        &mut self,
        mono: &str,
        mut rows: Vec<MonoThread>,
        cx: &mut Context<Self>,
    ) {
        rows.sort_by(|a, b| {
            b.last_activity_at
                .cmp(&a.last_activity_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        let state = self.channel_mut(mono);
        state.loaded = rows;
        state.started = true;
        state.exhausted = true;
        state.next = None;
        state.rev += 1;
        self.changed(cx);
    }

    /// Test support: the channel shows `hits` for the search text `text`, as a finished search
    /// would leave it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_channel_hits_for_test(
        &mut self,
        mono: &str,
        text: &str,
        hits: Vec<ThreadHit>,
        cx: &mut Context<Self>,
    ) {
        let state = self.channel_mut(mono);
        state.filter.search = text.to_owned();
        state.started = true;
        state.hits = hits;
        state.hits_exhausted = true;
        state.hits_next = None;
        state.rev += 1;
        self.changed(cx);
    }

    /// Test support: a live change of a thread, as the thread model reports it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn channel_live_for_test(
        &mut self,
        mono: &str,
        thread: &str,
        status: ThreadStatus,
        activity: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let meta = threads::ThreadMeta {
            status,
            ..Default::default()
        };
        self.channel_apply_live(mono, thread, &meta, activity, cx);
        self.changed(cx);
    }

    /// Test support: a new thread row reaches the channel.
    #[cfg(any(test, feature = "test-support"))]
    pub fn channel_insert_for_test(&mut self, row: &MonoThread, cx: &mut Context<Self>) {
        self.channel_insert(row, cx);
        self.changed(cx);
    }

    pub fn set_channel_chip(&mut self, mono: &str, chip: ChannelChip, cx: &mut Context<Self>) {
        if self.channel_filter(mono).chip != chip {
            self.channel_mut(mono).filter.chip = chip;
            self.channel_filter_changed(mono, cx);
        }
    }
    pub fn set_channel_from(&mut self, mono: &str, from: ChannelFrom, cx: &mut Context<Self>) {
        if self.channel_filter(mono).from != from {
            self.channel_mut(mono).filter.from = from;
            self.channel_filter_changed(mono, cx);
        }
    }
    pub fn set_channel_search(&mut self, mono: &str, text: &str, cx: &mut Context<Self>) {
        if self.channel_filter(mono).search != text {
            self.channel_mut(mono).filter.search = text.to_owned();
            self.channel_filter_changed(mono, cx);
        }
    }

    /// Drops what the old filter loaded and reads again.
    fn channel_filter_changed(&mut self, mono: &str, cx: &mut Context<Self>) {
        let state = self.channel_mut(mono);
        state.generation += 1;
        state.rev += 1;
        state.started = true;
        state.dirty = false;
        if let Some(cancel) = state.cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        state.loaded.clear();
        state.next = None;
        state.exhausted = false;
        state.loading = false;
        state.hits.clear();
        state.hits_next = None;
        state.hits_exhausted = false;
        state.searching = false;
        state.walk = None;
        let (searching, text) = (state.filter.searching(), state.filter.search.clone());
        if searching {
            self.search_threads(mono, &text, None, cx);
        } else {
            self.load_first_page(mono, cx);
        }
        self.changed(cx);
    }

    /// Reads the newest page of the channel (the filter's chip and From apply), replacing what
    /// was loaded. The read runs on the background executor.
    pub fn load_first_page(&mut self, mono: &str, cx: &mut Context<Self>) {
        let state = self.channel_mut(mono);
        state.generation += 1;
        state.rev += 1;
        state.started = true;
        state.loaded.clear();
        state.next = None;
        state.exhausted = false;
        state.dirty = false;
        self.read_page(mono, None, cx);
    }

    /// Reads the page older than the loaded ones. Nothing when there is none or a read runs.
    pub fn load_older_page(&mut self, mono: &str, cx: &mut Context<Self>) {
        let Some(state) = self.threads.channels.get(mono) else {
            return;
        };
        if state.exhausted || state.loading || state.filter.searching() {
            return;
        }
        let Some(after) = state.next.clone() else {
            return;
        };
        self.read_page(mono, Some(after), cx);
    }

    fn read_page(&mut self, mono: &str, after: Option<ThreadCursor>, cx: &mut Context<Self>) {
        let state = self.channel_mut(mono);
        state.loading = true;
        let generation = state.generation;
        let filter = state.filter.thread_filter();
        let store = self.store.clone();
        let owner = mono.to_owned();
        let work = cx.background_executor().spawn(async move {
            let conn = connection(&store)?;
            store::page(&conn, &owner, &filter, after.as_ref())
        });
        let mono = mono.to_owned();
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| this.page_read(&mono, generation, result, cx));
        })
        .detach();
    }

    /// Applies a page read when the filter has not changed since it started.
    fn page_read(
        &mut self,
        mono: &str,
        generation: u64,
        result: Result<store::ThreadPage, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.threads.channels.get_mut(mono) else {
            return;
        };
        if state.generation != generation {
            return;
        }
        state.loading = false;
        state.rev += 1;
        match result {
            Ok(page) => {
                // A live change may have put a row here that the page holds too: the loaded copy
                // is the newer one.
                for row in page.threads {
                    if !state.loaded.iter().any(|loaded| loaded.id == row.id) {
                        let at = position_of(&state.loaded, &row);
                        state.loaded.insert(at, row);
                    }
                }
                state.exhausted = page.next.is_none();
                state.next = page.next;
            }
            Err(error) => {
                eprintln!("mono threads: cannot read a page of {mono}: {error}");
                state.exhausted = true;
            }
        }
        self.channel_walk_ready(mono, cx);
        self.channel_refresh(mono, cx);
        self.changed(cx);
    }

    /// Searches the Mono's threads: root posts and replies, case-insensitive, combined with the
    /// chip and From of the filter. `cursor` is `None` for the first page, else the `hits_next`
    /// of the page before. The read runs on the background executor.
    pub fn search_threads(
        &mut self,
        mono: &str,
        text: &str,
        cursor: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let state = self.channel_mut(mono);
        if cursor.is_none() {
            state.generation += 1;
            state.hits.clear();
            state.hits_next = None;
            state.hits_exhausted = false;
            if let Some(cancel) = state.cancel.take() {
                cancel.store(true, Ordering::Release);
            }
        } else if state.searching || state.hits_exhausted {
            return;
        }
        state.searching = true;
        let generation = state.generation;
        let filter = state.filter.thread_filter();
        let cancel = Arc::new(AtomicBool::new(false));
        state.cancel = Some(cancel.clone());
        let (store, owner, text) = (self.store.clone(), mono.to_owned(), text.to_owned());
        let skip = cursor.unwrap_or(0);
        let work = cx.background_executor().spawn(async move {
            // A search a newer keystroke replaced never reaches the store.
            if cancel.load(Ordering::Acquire) {
                return Ok(None);
            }
            #[cfg(any(test, feature = "test-support"))]
            SEARCH_RUNS.fetch_add(1, Ordering::SeqCst);
            let conn = connection(&store)?;
            let roots = store::search_roots(&conn, &owner, &text, &filter, store::SEARCH_CAP)?;
            let threads = store::thread_sessions(&conn, &owner)?;
            // The reply search reads (and may index) many transcripts: it runs on its own
            // reader, so the store the window uses stays free for the main thread.
            let reader = locked(&store)?.search_reader()?;
            let replies = match reader {
                Some(reader) => {
                    reader.thread_reply_hits(&owner, &text, &threads, store::SEARCH_CAP, &cancel)?
                }
                None => locked(&store)?.thread_reply_hits(
                    &owner,
                    &text,
                    &threads,
                    store::SEARCH_CAP,
                    &cancel,
                )?,
            };
            if cancel.load(Ordering::Acquire) {
                return Ok(None);
            }
            store::merge_hits(
                &conn,
                &owner,
                &text,
                &filter,
                roots,
                replies,
                skip,
                store::PAGE_SIZE,
            )
            .map(Some)
        });
        let mono = mono.to_owned();
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.hits_read(&mono, generation, skip, result, cx)
            });
        })
        .detach();
    }

    fn hits_read(
        &mut self,
        mono: &str,
        generation: u64,
        skip: usize,
        result: Result<Option<HitPage>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.threads.channels.get_mut(mono) else {
            return;
        };
        if state.generation != generation {
            return;
        }
        state.searching = false;
        state.rev += 1;
        match result {
            Ok(Some(page)) => {
                state.hits.truncate(skip);
                state.hits.extend(page.hits);
                state.hits_exhausted = page.next.is_none();
                state.hits_next = page.next;
            }
            Ok(None) => return,
            Err(error) => {
                eprintln!("mono threads: cannot search {mono}: {error}");
                state.hits_exhausted = true;
            }
        }
        self.channel_walk_ready(mono, cx);
        self.channel_refresh(mono, cx);
        self.changed(cx);
    }

    /// A live change of a thread (a new thread, a reply, a status change): a loaded row takes the
    /// new values and moves to the newest end of the loaded list, without reloading a page. A
    /// row that no longer passes the chip or From leaves the list. A thread the loaded pages do
    /// not hold may now belong in them (a reply made it the newest, it became Running): the
    /// newest page is read again.
    pub(super) fn channel_apply_live(
        &mut self,
        mono: &str,
        thread: &str,
        meta: &threads::ThreadMeta,
        activity: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if let Some(row) = self.thread_ui.rows.get_mut(thread) {
            apply_meta(row, meta, activity);
        }
        let Some(state) = self.threads.channels.get_mut(mono) else {
            return;
        };
        let filter = state.filter.thread_filter();
        state.rev += 1;
        let mut in_hits = false;
        for hit in &mut state.hits {
            if hit.thread.id == thread {
                apply_meta(&mut hit.thread, meta, activity);
                in_hits = true;
            }
        }
        let searching = state.filter.searching();
        let Some(at) = state.loaded.iter().position(|row| row.id == thread) else {
            // Searching: a thread that is not a hit may match now. Not searching: it may pass
            // the chip and belong in the newest page.
            let wanted = if searching {
                activity.is_some() && !in_hits
            } else {
                true
            };
            if state.started && wanted {
                state.dirty = true;
            }
            self.channel_refresh(mono, cx);
            return;
        };
        let mut row = state.loaded.remove(at);
        apply_meta(&mut row, meta, activity);
        if filter.matches(&row) {
            let to = if activity.is_some() {
                position_of(&state.loaded, &row)
            } else {
                at.min(state.loaded.len())
            };
            state.loaded.insert(to, row);
        }
    }

    /// A new thread row: it joins the newest end of the loaded list when it passes the filter.
    pub(super) fn channel_insert(&mut self, row: &MonoThread, cx: &mut Context<Self>) {
        let Some(state) = self.threads.channels.get_mut(&row.mono_id) else {
            return;
        };
        state.loaded.retain(|loaded| loaded.id != row.id);
        state.rev += 1;
        if state.filter.searching() {
            state.dirty = true;
            let mono = row.mono_id.clone();
            self.channel_refresh(&mono, cx);
            return;
        }
        if state.filter.thread_filter().matches(row) {
            let at = position_of(&state.loaded, row);
            state.loaded.insert(at, row.clone());
        }
    }

    /// Reads what a live change left out of the channel: the search again, or the newest page
    /// merged into the loaded ones. One read at a time; a change that comes meanwhile is read
    /// when it ends.
    fn channel_refresh(&mut self, mono: &str, cx: &mut Context<Self>) {
        let Some(state) = self.threads.channels.get_mut(mono) else {
            return;
        };
        if !state.dirty || state.loading || state.searching {
            return;
        }
        state.dirty = false;
        if state.filter.searching() {
            let text = state.filter.search.clone();
            self.search_threads(mono, &text, None, cx);
            return;
        }
        state.loading = true;
        let generation = state.generation;
        let filter = state.filter.thread_filter();
        let (store, owner) = (self.store.clone(), mono.to_owned());
        let work = cx.background_executor().spawn(async move {
            let conn = connection(&store)?;
            store::page(&conn, &owner, &filter, None)
        });
        let mono = mono.to_owned();
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.newest_read(&mono, generation, result, cx)
            });
        })
        .detach();
    }

    /// The newest page arrived: the rows the channel does not hold join it. The cursor of the
    /// older pages stays (only a channel that had nothing takes the page's).
    fn newest_read(
        &mut self,
        mono: &str,
        generation: u64,
        result: Result<store::ThreadPage, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.threads.channels.get_mut(mono) else {
            return;
        };
        if state.generation != generation {
            return;
        }
        state.loading = false;
        state.rev += 1;
        match result {
            Ok(page) => {
                let empty = state.loaded.is_empty();
                for row in page.threads {
                    if !state.loaded.iter().any(|loaded| loaded.id == row.id) {
                        let at = position_of(&state.loaded, &row);
                        state.loaded.insert(at, row);
                    }
                }
                if empty {
                    state.exhausted = page.next.is_none();
                    state.next = page.next;
                }
            }
            Err(error) => eprintln!("mono threads: cannot refresh {mono}: {error}"),
        }
        self.channel_refresh(mono, cx);
        self.changed(cx);
    }

    /// The thread before or after `current` in the filtered list (T13): `delta` -1 is the one
    /// above in the channel (older), +1 the one below (newer); with search text it walks the
    /// hits in rank order. When the walk leaves what is loaded and more exists, the next page is
    /// read and the thread page opens when it arrives (the answer is `None` until then).
    pub fn adjacent_thread(
        &mut self,
        mono: &str,
        current: &str,
        delta: i64,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let state = self.threads.channels.get(mono)?;
        let (ids, past_start_loads, past_end_loads) = if state.filter.searching() {
            let ids: Vec<String> = state.hits.iter().map(|h| h.thread.id.clone()).collect();
            (ids, false, !state.hits_exhausted)
        } else {
            // Display order: oldest first.
            let ids: Vec<String> = state.loaded.iter().rev().map(|r| r.id.clone()).collect();
            (ids, !state.exhausted, false)
        };
        match walk(&ids, current, delta) {
            Walk::Found(id) => Some(id),
            Walk::PastStart if past_start_loads => {
                self.channel_mut(mono).walk = Some((current.to_owned(), delta));
                self.load_older_page(mono, cx);
                None
            }
            Walk::PastEnd if past_end_loads => {
                let (text, next) = {
                    let state = self.channel_mut(mono);
                    state.walk = Some((current.to_owned(), delta));
                    (state.filter.search.clone(), state.hits_next)
                };
                self.search_threads(mono, &text, next, cx);
                None
            }
            _ => None,
        }
    }

    /// A page arrived: finish the walk that waited for it.
    fn channel_walk_ready(&mut self, mono: &str, cx: &mut Context<Self>) {
        let Some((current, delta)) = self
            .threads
            .channels
            .get_mut(mono)
            .and_then(|state| state.walk.take())
        else {
            return;
        };
        // When the walk leaves the list again it asked for another page and waits for it.
        if let Some(next) = self.adjacent_thread(mono, &current, delta, cx) {
            self.open_thread_page(mono, &next, None, cx);
        }
    }

    /// The hook of the thread page (part of the Threads surface): selects the thread of `mono`,
    /// optionally scrolled to `scroll_to_row`, by storing the route the UI consumes with
    /// [`Self::take_pending_thread_route`]. The thread's view is the page's to load: a report
    /// thread gets its session only with its first reply. The caller has the Mono open already
    /// (`open`).
    pub fn open_thread_page(
        &mut self,
        mono: &str,
        thread: &str,
        scroll_to_row: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.channel_mut(mono).pending_route = Some((thread.to_owned(), scroll_to_row));
        self.changed(cx);
    }

    /// The route a search hit or a hotkey asked for, once.
    pub fn take_pending_thread_route(&mut self, mono: &str) -> Option<(String, Option<usize>)> {
        self.threads.channels.get_mut(mono)?.pending_route.take()
    }
    /// The route waiting for the UI, without taking it.
    pub fn pending_thread_route(&self, mono: &str) -> Option<(String, Option<usize>)> {
        self.threads.channels.get(mono)?.pending_route.clone()
    }
}

fn apply_meta(row: &mut MonoThread, meta: &threads::ThreadMeta, activity: Option<u64>) {
    row.status = meta.status;
    row.unread = meta.unread;
    row.seen_rows = meta.seen_rows as u64;
    row.reply_count = meta.replies;
    if let Some(at) = activity {
        row.last_activity_at = at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn walking_a_list_finds_the_neighbour_and_reports_where_it_runs_out() {
        let list = ids(&["old", "mid", "new"]);
        assert_eq!(walk(&list, "mid", 1), Walk::Found("new".into()));
        assert_eq!(walk(&list, "mid", -1), Walk::Found("old".into()));
        assert_eq!(walk(&list, "old", -1), Walk::PastStart);
        assert_eq!(walk(&list, "new", 1), Walk::PastEnd);
        assert_eq!(walk(&list, "old", 2), Walk::Found("new".into()));
        assert_eq!(walk(&list, "gone", 1), Walk::Missing);
        assert_eq!(walk(&[], "x", 1), Walk::Missing);
    }

    #[test]
    fn chip_and_from_map_to_the_keyset_filter() {
        let mut filter = ChannelFilter::default();
        assert_eq!(filter.thread_filter(), ThreadFilter::default());
        filter.chip = ChannelChip::Unread;
        filter.from = ChannelFrom::OtherMonos;
        let mapped = filter.thread_filter();
        assert!(mapped.unread_only && mapped.status.is_none());
        assert_eq!(mapped.source, Some(ThreadSource::Mono));
        filter.chip = ChannelChip::NeedsInput;
        assert_eq!(
            filter.thread_filter().status,
            Some(ThreadStatus::NeedsInput)
        );
        assert!(!filter.searching());
        filter.search = "  x ".into();
        assert!(filter.searching());
    }
}
