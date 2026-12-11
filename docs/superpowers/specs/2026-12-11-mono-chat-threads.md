# Mono chat threads: Slack-style threads for every Mono - design

Status: design spec for review, not scheduled. Date: 2026-12-11. Native GPUI app only (the Tauri
app is archived). Source: the owner's brief, the approved HTML mockup (`docs/superpowers/specs/assets/2026-12-11-mono-chat-threads-mockup.html`,
not in the repo), a read-only feasibility session on Ardia, and the owner's answers to the
interview of 2026-12-11 (decisions T1 to T22 below) and the owner's follow-up decisions U1 to U7
(2026-12-12, after review of PR #253). All final. No code.
`file:line` citations are of `main` at `f4b43b5c`. Abbreviations: `CORE` = `crates/monocode-core/src`,
`MONOS` = `crates/zptah-monos/src/monos`, `CONV` = `crates/zptah-conversation/src/conversation`,
`BASE` = `crates/zptah-base/src`, `SHELL` = `crates/zptah-shell/src/shell`.

## Decisions from the owner (2026-12-11)

| # | Decision |
|---|---|
| T1 | The main Mono chat becomes a **channel** of root posts. Every message sent from the main composer starts a new thread; the Mono replies only inside that thread. |
| T2 | Each thread is its own harness session, independent of the others: a thread knows nothing about other threads (shared memory and soul aside). Threads of one Mono run in parallel. |
| T3 | **No limit** on concurrently running threads, per Mono or app-wide. Every thread runs as soon as it has work. |
| T4 | Habit, heartbeat and workflow reports each create a new root post named by source only (`Habit · <name>`, `Heartbeat`, `Workflow · <name>`; never the Mono's name) with run time info. Opening a report shows it; the first reply starts a thread session seeded with that report. |
| T5 | A heartbeat with nothing to report creates **no** root post (today's `discard_quiet_heartbeat` stays). |
| T6 | Async events go to the thread that caused them: delegated session completions and "needs input" go to the thread that started the session; a Mono-to-Mono reply goes to the thread that sent the message. |
| T7 | Existing single-session history migrates into one root thread "Earlier conversation". |
| T8 | No per-thread reset, rename, open in tab, copy link or archive. Instead a **Compact thread** action: the Mono writes a summary of the thread in its current provider session, then the thread continues in a fresh provider session that starts from that summary (soul and memory included). The automatic 80 percent rotation stays, per thread. |
| T9 | Mono state writes (soul, memory, habits, heartbeat, workflows) go through one FIFO queue per Mono: first in, first written, later writes wait. A `soul.update` whose `expectedHash` is stale is **rejected** with a conflict; it is never applied over another thread's change. |
| T10 | Browser (Ardia): lock per conversation (thread session) instead of per Mono; an approval card blocks only its own thread; a small process-wide lock around `keep_focus` plus `tabs_open`. A spike with the real Ardia daemon is the first step of PR 1, for confirmation only. If it fails, the browser part stops and the owner is asked; there is no planned fallback. |
| T11 | The Chief is **out of scope**. It keeps its one session. Threads for the Chief get their own spec. |
| T12 | Phone and web companion and the Host protocol are **out of scope**; they get their own spec. Interim rule in this spec: `Mono.session_id` keeps pointing at the "Earlier conversation" thread's session, so the phone keeps working on that thread as today. That thread therefore carries no "Archived" label. |
| T13 | Hotkeys: the per-Mono global hotkeys (`ctrl-alt-1..9` by default) keep toggling the floating panel. `Esc` in the thread page closes it. `secondary-shift-]` and `secondary-shift-[` go to the next and previous thread of the filtered list. No new global hotkey. |
| T14 | Thread search: case-insensitive text match over root posts and all replies of the open Mono's threads; filters the channel and combines with the chips and "From"; a thread that matches in a reply shows one highlighted excerpt line; opening it scrolls to the matching reply. Only the saved local transcript; not across Monos, not inside delegated sessions. Each thread also appears in the app's global search, and opening that hit opens that thread. |
| T15 | Agent Dock and sidebar: the seat badge counts **unread threads** (not rows). Seat state is derived from all threads: waiting if any thread needs input, working if any runs, failed if a thread's latest turn failed; priority stays waiting > failed > limit > unread. The sidebar row shows "N running" and a pink dot when a thread needs input. A new report root post that nobody opened counts as unread. |
| T16 | Floating panel (440 px): opens on the channel (root posts and main composer, a small filter button instead of the filter bar). Clicking a post swaps the panel to the thread (header with `<` back, Compact, status). The hotkey toggles the panel, which remembers the open thread. `Esc` in a thread goes back to the channel; in the channel it closes the panel. A dock click on a Mono with a thread that needs input opens that thread directly. |
| T17 | The thread is a new page `Route::Thread` of the Mono details panel on the right (shared with Overview, Sessions, Habits, Documents, Changes, Activity). Opening a session card from a thread opens `Route::Session`, whose header gets "Back to thread". |
| T18 | UI per the approved mockup: tab bar, sidebar with Monos, center column and composer unchanged. Slack-like posts (avatar, name, time, text, no bubbles); under a post with replies a compact row (Mono avatar, "N replies" link, status pill, unread dot) that on hover expands into a bordered box with "Last reply X ago" and a chevron; no hover toolbar. |
| T19 | Thread page: header "Thread" + status pill + Compact icon + close X; root post, "N replies" divider, replies, session and question cards, then the composer right under the last reply. The thread composer is the Mono composer (attach, model picker, permission mode, send). |
| T20 | Filter bar above the channel: chips All threads / Running / Needs input / Unread, a "From" dropdown (All / You / Habit / Heartbeat / Workflow / Other Monos) combinable with the chips, and a search box (T14). |
| T21 | Confirmed (U1). A message from another Mono (not a reply) creates a root post in the target's channel named after the sending Mono, filtered under "From: Other Monos". |
| T22 | Native desktop app only. Tests pass on Linux CI and the macOS workflow, with no timing-dependent tests. |

## Follow-up decisions from the owner (2026-12-12)

| # | Decision | Where |
|---|---|---|
| U1 | T21 confirmed: a message from another Mono creates a new root post in the receiving Mono's channel. | 7 |
| U2 | Keep the "Failed" pill: shown when a thread's last turn failed (usage limit, provider crash, network), so the user sees which thread failed. The Agent Dock's failed dot stays. | 10.1, 10.6 |
| U3 | Hidden flag `monos.threads`, off until PR 3. Threads live in their own SQLite table `mono_threads` (not a JSON setting key), with indexes on `(mono_id, last_activity_at)` and `(mono_id, status)`. Transcripts stay in the existing session storage and load only when a thread opens. A schema migration adds the table. | 5.1, 12 |
| U4 | "Reset Mono" is removed entirely: each thread has its own context, so no reset is needed. The existing reset feature and UI (`MONOS/reset.rs`) are removed in the PR plan. | 5.4, 12 |
| U5 | Scale: design for a Mono with up to a million threads (virtualized channel list, keyset pagination by `last_activity_at`, indexed counts, FTS5 search, only running threads hold a harness process). | 13 |
| U6 | A thread whose provider session file is gone (Claude Code deletes sessions after `cleanupPeriodDays`, about 30 days) continues transparently: on reply the app starts a fresh provider session seeded with a summary built from the app's own transcript (the Compact mechanism), so every thread can always continue. | 6.2 |
| U7 | Retention and cleanup are deferred (future work, section 16). Size estimate from the owner's real database: a Mono exchange is about 15 to 25 KB, an average session transcript about 104 KB (max 6.4 MB); at 500 threads a month that is about 50 to 125 MB a month of transcripts plus 30 to 50 percent for FTS, about 1 to 2 GB a year in total, fine for SQLite with indexes and paging. | 16 |

## 1. Goals

1. One Mono can work on several unrelated topics at once, each in its own context, without the
   topics leaking into each other.
2. The owner sees at a glance which topics run, wait for them or are done, and opens any one in one
   click.
3. Background reports (habits, heartbeats, workflows) stop interleaving with the owner's
   conversations; each is a post that can be discussed on its own.
4. Async results land where the work was asked for.
5. Parallel threads never lose a write to the Mono's soul, memory or schedules.
6. Existing history and the phone stay usable through the change.

## 2. Non-goals

- Phone and web companion UI, the Host protocol (T12). Only the interim rule of T12.
- The Chief (T11).
- A limit or queue on running threads (T3).
- Per-thread reset, rename, open in tab, copy link, archive, delete (T8), and any Mono reset (U4).
- Retention, cleanup or trimming of old threads (U7, section 16).
- Thread search across Monos or inside delegated sessions (T14).
- Shared context between threads beyond soul and memory (T2).
- Preventing the harness from editing the Mono's files directly with its own file tools: the
  queue covers the app tool and the app UI (section 8.4).
- btw side threads for Monos (`CONV/btw.rs:1801-1806` keeps them off; they are stateless and
  read-only, not a model for this).

## 3. What exists today (verified on `f4b43b5c`)

### 3.1 One session per Mono

- `pub struct Mono` (`CORE/mono.rs:53`) holds `session_id: Option<i64>` (`:55`), the queue
  `outbox: Vec<Message>` (`:78`), `pending_reports` (`:79`) and `quiet_reports` (`:83`), which are
  posted into "the" chat, `habit_sessions` (`:88`), the unread mark `seen_rows: usize` (`:89`) and
  `peer_inbox` (`:115`). `Launch` is at `:320-343`.
- The roster is one JSON blob under the setting key `mono-roster` (`Roster::load` `:401`, `save`
  `:434-439`), in SQLite through `Store::setting` / `save_setting` (`CORE/store.rs:297-319`). App
  writes go through `Monos::save` / `save_reporting` (`MONOS/mod.rs:1161-1210`), one ordered task
  chain.
- A Mono chat is an ordinary session row. It is classified only by roster membership:
  `is_mono_session` (`MONOS/mod.rs:912-921`), `Roster::of_session` (`CORE/mono.rs:465-467`, matches
  `session_id`), `hidden_sessions` (`:382`).
- `ensure_chat` (`MONOS/mod.rs:1211-1453`) creates the session on first use (`db.create` `:1257`,
  title = Mono label, Auto access), sets `session_id` (`:1300`), builds a `Conversation`, calls
  `configure_mono` (`CONV/mono.rs:457-500`) and subscribes to `MonoSubmitted` and the other events
  (`:1335-1420`).
- `Monos` keys by Mono id: `chats` (`MONOS/mod.rs:179`), `loading_chats` (`:185`),
  `completion_work` (`:291`), `inflight` (`:332`), `routes` (`:335`), `peer_sends` (`:341`). The
  floating panel, `chat()`, `open_chat()`, `pane_chat()` and `mobile_send()` (`:1064-1109`) resolve
  by Mono id.

### 3.2 Dispatch

- The composer emits `MonoSubmitted`; `enqueue_with` (`MONOS/mod.rs:1564-1603`) pushes a `Message`
  to the outbox and calls `dispatch` (`:1632-1743`). `dispatch` posts `quiet_reports` and
  `pending_reports` with `mono_post` (`CONV/mono.rs:795-831`, rows written straight to the
  transcript, not a turn, only while not busy), then `next_message` (`:1745-1757`) hands one message
  to `Conversation::mono_dispatch` (`CONV/mono.rs:577-656`).
- Internal messages wait until the chat is idle; user messages steer a running turn when the
  provider can steer. So there is one turn at a time per Mono because there is one `Conversation`.
- `chat_changed` (`MONOS/mod.rs:1758-1823`) clears `inflight`, requeues failures, calls
  `peer_turn_finished` and `check_completions` and dispatches again.

### 3.3 Context rotation and reset

- Resume is `--resume <provider_id>` (`CORE/provider.rs:1959`; Codex `thread/resume` `:739`). One
  `provider_id` per app session row.
- At 80 percent context (`BASE/runtime.rs:533-606`) the next turn drops `provider_id`, records the
  old id with `provider_files::rotate` (`CORE/mono/provider_files.rs:198-210`) and starts a new
  provider session with the full intro (soul, memory, rules, re-sent because the receipt
  `mono-context:{session}` no longer matches, `:547`, `:586-593`) plus `rotation_brief`
  (`CORE/mono.rs:642-690`), a deterministic excerpt of recent exchanges. No LLM summary. Same app
  session, same transcript.
- `run_reset` and `finish_reset` (`MONOS/reset.rs:169-329`) delete the Mono's session, clear
  `session_id`, `seen_rows` and delivered outbox items, end browser grants for the old
  conversation and delete provider files.

### 3.4 Async events

- `report_to` (`MONOS/host.rs:223-232`) encodes `origin_turn = (caller_session << 32) | turn`; a
  habit run uses `(run_chat << 32)` with `each = true`. `ready_batches` (`:170-207`) groups by it.
- `check_completions` (`MONOS/host.rs:2403-2476`) enqueues `[Delegated work completed]`
  (`:287-332`) with `enqueue(mono_id, ..)` (`:2463-2469`): "Always the Mono's chat".
- `check_waiting_inputs` (`MONOS/needs_input.rs:51-91`) enqueues the needs-input notice into the
  Mono's outbox (`:67-73`), also "Always the Mono's chat".
- Mono-to-Mono: `monos.send` (`MONOS/host.rs:1643`) → `peer_send` (`:1942-1972`; depth counted only
  when `sender.session_id == Some(session)`, `:1955-1957`) → `enqueue_peer` (`MONOS/mod.rs:1533-1562`).
  The reply is taken when the target's turn ends (`peer_turn_finished`, `:1503-1531`) and enqueued
  into the sender's chat. `app_caller` (`MONOS/host.rs:435-515`) maps a calling session to a Mono
  through `of_session` or `running`.
- Habits and heartbeats (`MONOS/scheduler.rs`): one run app-wide at a time (`:1565`), a hidden
  session per run (`start_run` `:1660-1783`), report pushed into `pending_reports` with its
  `mono-card:` cards (`habit_changed` `:1785-1916`, `:1901-1908`). Run data: `RunningHabit.started`
  and `.launched` (`:1753-1754`), `Run{at, duration_ms, outcome, report, error}`
  (`CORE/mono/habits.rs:327-333`), `Habit.schedule` (`:297`). A quiet heartbeat is deleted
  (`discard_quiet_heartbeat` `:1442`).
- Workflows: `summary::deliver` (`crates/zptah-monos/src/workflows/summary.rs:43-65`) calls
  `Monos::workflow_post` (`MONOS/host.rs:772-792`) for `reportTo` plus the caller Mono, which pushes
  into `pending_reports`.
- Cards: `mono-card` rows (`MONOS/cards.rs`); `refresh_cards` (`:453-540`) works only on
  `self.chat()`; `hold_card` (`:542-548`) attaches to a habit run or `pending_reports`;
  `card_action` (`:550-646`) enqueues a choice to the Mono.

### 3.5 Mono state writes

- Files under `<data>/monos/<id>/` (`CORE/mono/files.rs:5-17`): `SOUL.md`, `MEMORY.md`,
  `memory/*.md`, `habits.json`, `heartbeat.json`, `workflows.json`, `workflow-runs/`.
- Writers: the harness through the app tool (`MONOS/host.rs:1766-1790`, `call_work` on a background
  thread: `soul.update` → `files::save(.., expectedHash)`, `memory.*` → `memory::edit`, `habits.*` →
  `habits::update`), the app UI (`MONOS/memory_ui.rs:425`, `:481`), the scheduler
  (`habits::update_checked`, `heartbeat::update`).
- Today: a process-wide `FILES_LOCK` (`CORE/mono/files.rs:54`) around `read` (`:287`) and `save`
  (`:316`), atomic temp plus rename, and a hash check returning `CONFLICT` (`:319-324`).
  `memory::edit` (`CORE/mono/memory.rs:260-303`), `habits::update_checked` (`habits.rs:539-566`)
  and `heartbeat::update` retry up to 5 times. Soul and memory are read when a turn starts
  (`BASE/runtime.rs:528-532`) and re-sent only when the per-session receipt changes.

### 3.6 Browser

- One gate per Mono (`CORE/mono/browser/server.rs:13`, `gate_for` `:57-73`). `Inner.run: Mutex<()>`
  (`gate.rs:631`) lets one browser call run at a time across all of a Mono's sessions. `take_turn`
  (`:1050-1071`) returns `CARD_PENDING` (`:90`) at once when the Mono's approval queue has any card
  (`card_pending` `:1073-1080`, `trust/approval.rs:11`, `has_pending` `:295`), `BROWSER_BUSY`
  (`:92`) after `RUN_WAIT` 90 s (`:78`).
- `State.page` (`gate.rs:615-618`) is one remembered page per Mono; `State.routes` (`:620`) is one
  route per app session id. The route comes from `process::owner()` (`CORE/mono/browser.rs:705`),
  the app session id of the run.
- Ardia: `session_name(mono_id, conversation)` (`ardia/upstream.rs:280-293`) gives
  `zptah-<monoId>-<conversation>`, `conversation` = the run's app session id (`:570`). `convs` and
  `trust` are per conversation (`:236`, `:238`); `MAX_TABS = 8` per conversation (`:59`, enforced
  `:767-771`). `Controller::keep_focus` (`ardia/controller.rs:531-545`) wraps `tabs_open`
  (`upstream.rs:776`, `runner.rs:597-614`) and is process-wide.
- UI: `browser_approval_refresh` (`MONOS/browser_approval.rs:263-318`) pushes all of the Mono's
  cards, unfiltered, into the one Mono chat; "Stop browser" (`:346-353`) stops only
  `chats[mono_id]`.

### 3.7 UI

- `render_mono` (`CONV/mono.rs:1038`) draws the transcript, failed queue, notices, browser and
  approval shelves, then `mono_composer_box` (`:1390-1535`; model pill, access pill, context meter
  `:1709`, send) wrapped by the question overlay (`:1201-1221`).
- Right panel: `Overview` (`MONOS/overview.rs:94-160`) with a `PanelStack` (`MONOS/panel_stack.rs:81-170`,
  one active route, reset on Mono change); `Route` (`MONOS/panels.rs:29-37`) and `route_page`
  (`:1340`, `Route::Session` `:1358-1387`).
- Unread: `seen_rows` counts rows; the dock count (`MONOS/dock_feed.rs:162-178`) and the sidebar
  (`MONOS/mod.rs:2081-2096`) use the same formula. The sidebar row (`rail_impl` `:1970`, layout
  `:2112-2255`) has avatar, state dot, name and unread badge, no status text.
- Floating panel (`MONOS/floating.rs`): 440 by 560, draws the same `Conversation` entity; one
  entity is drawn in one window at a time (`:701-710`), others get `placeholder_surface` (`:639`).
- Hotkeys (`MONOS/hotkeys.rs`): `<modifiers>+1..9` toggle a Mono's floating panel (`press` `:49-55`).
- Search (`MONOS/search.rs`): `search_conversations()` returns the open Mono chats for global search
  (`SHELL/search.rs:210`, `:389`); `open_search_session` maps a hit to its Mono via `of_session`.

## 4. Concept

```
Mono "7 bò"
 ├─ channel (thread index, newest at the bottom)
 │   ├─ Thread "Earlier conversation"  origin=Earlier   session=old Mono.session_id
 │   ├─ Thread "Release 0.3.5 tonight?" origin=User     session=S1   (running)
 │   ├─ Thread "Habit · Review open PRs" origin=Habit   session=None until first reply
 │   └─ Thread "Workflow · Ticket pipeline" origin=Workflow session=S2
 └─ shared: soul, memory, habits, heartbeat, workflows  (written through the update queue)
```

A thread is a pair: an index entry (what the channel shows) and, once it has been replied to, one
app session row with its own `Conversation`, provider session, outbox, browser conversation and
unread mark. Every per-Mono structure of section 3 that means "the chat" becomes per thread.

## 5. Data model and migration

### 5.1 Thread table (`mono_threads`)

Threads live in their own SQLite table, not in a setting key (owner decision U3). App-owned
tables go where the app keeps its other own tables: in the native store's database
(`CORE/store.rs:194-216`, next to `BROWSER_TABLES`) and, in the shared store mode, in the native
settings database (`CORE/store/shared/settings.rs:64-73`), never in the desktop schema, which
this app does not change. A `MONO_THREADS_TABLE` constant in the new module `CORE/mono/threads.rs`
is executed in both places, like `BROWSER_TABLES`.

```sql
CREATE TABLE IF NOT EXISTS mono_threads(
  id TEXT PRIMARY KEY,                 -- uuid v4, stable
  mono_id TEXT NOT NULL,
  source TEXT NOT NULL,                -- 'you' | 'habit' | 'heartbeat' | 'workflow' | 'mono' | 'earlier'
  source_ref TEXT,                     -- JSON: habit id and name, workflow id, name and run id, sender Mono and peer message id
  author TEXT NOT NULL,                -- "You", "Habit · Review open PRs", "Heartbeat", "Workflow · ...", sender Mono name
  root_excerpt TEXT NOT NULL,          -- first 500 chars of the first user message or the report body
  root_body TEXT,                      -- full report body and run info JSON for report threads; NULL for 'you'
  status TEXT NOT NULL,                -- 'running' | 'needs_input' | 'failed' | 'done' | 'quiet'
  reply_count INTEGER NOT NULL DEFAULT 0,
  last_activity_at INTEGER NOT NULL,   -- ms; root creation, then every new reply or status change
  unread INTEGER NOT NULL DEFAULT 0,   -- 0 or 1
  seen_rows INTEGER NOT NULL DEFAULT 0,-- transcript rows seen (replaces Mono.seen_rows)
  session_id INTEGER,                  -- NULL for a report nobody replied to yet
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS mono_threads_activity ON mono_threads(mono_id, last_activity_at DESC, id);
CREATE INDEX IF NOT EXISTS mono_threads_status ON mono_threads(mono_id, status);
CREATE INDEX IF NOT EXISTS mono_threads_unread ON mono_threads(mono_id) WHERE unread = 1;
CREATE UNIQUE INDEX IF NOT EXISTS mono_threads_session ON mono_threads(session_id) WHERE session_id IS NOT NULL;
CREATE VIRTUAL TABLE IF NOT EXISTS mono_threads_fts USING fts5(
  root_excerpt, content='mono_threads', content_rowid='rowid', tokenize='trigram case_sensitive 0'
);
-- plus insert, update and delete triggers that keep mono_threads_fts in sync
```

- **Schema migration:** the table, indexes and FTS table are created with `IF NOT EXISTS` at
  store open, as `BROWSER_TABLES` is. Later column changes follow the `PRAGMA table_info` pattern
  already used for `native_sessions` (`CORE/store.rs:217-230`).
- **Status** is persisted, so the counts survive a restart. At app start every `running` row is
  set to `done` (no harness process survives a restart), and `needs_input` is recomputed when a
  thread's view loads.
- **Unread:** `unread = 1` when a new assistant row arrives while the thread page is not visible,
  or when a report thread is created; `0` when the thread is opened (and `seen_rows` is set to the
  row count).
- **Transcripts** stay in the existing session storage (`native_rows`, or `mono_blocks` in the
  shared mode) and load only when a thread is opened or routed to (section 13).
- In memory, `Monos` keeps only the **loaded page** of each Mono's channel, the **live** threads
  (running, needs input, open in a view) and a reverse map `session_id → (mono, thread)` for those.
  Lookups of other sessions go through the unique `session_id` index.
- The root post of a `you` thread is the first user message; the transcript keeps it as its first
  row and the thread page hides that row because it draws the root post itself.
- Thread sessions are hidden from the sidebar and session lists, but **not** through
  `Roster.hidden_sessions` (a JSON list in the roster blob, saved whole): the lists consult the
  `mono_threads.session_id` index instead (13.5). The Earlier thread's session stays in
  `hidden_sessions` as today.
- Writes go through one ordered writer per store (a task chain like `Monos::save`,
  `MONOS/mod.rs:1161-1210`), so a status change never lands before the row's insert.

New Rust types in `CORE/mono/threads.rs`: `MonoThread` (one row), `ThreadSource`, `ThreadStatus`,
`RunInfo {started_ms, finished_ms, schedule, run_number}` (inside `root_body`), a `ThreadPage`
cursor `(last_activity_at, id)` and a `ThreadCounts {running, needs_input, unread, failed}`.

### 5.2 Changes to existing structs

| Field | Change |
|---|---|
| `Mono.session_id` | Kept. Points at the "Earlier conversation" thread's session (T12). Not used for routing anymore, only by the phone code. |
| `Mono.outbox: Vec<Message>` | `Message` gets `thread: Option<String>` (serde default None = the Earlier thread). |
| `Mono.pending_reports`, `quiet_reports` | Replaced by report threads (section 7). Existing entries are converted at migration and the fields stay readable for one release, then removed. |
| `Mono.seen_rows` | Moved into `mono_threads.seen_rows`. Kept on the Mono for the phone (T12), equal to the Earlier thread's. |
| `Launch` | New `thread: Option<String>` (serde default None = Earlier). `origin_turn` keeps its encoding; the caller session in its high bits is now a thread session. |
| `PeerMessage` | New `reply_thread: Option<String>` (the sender's thread) and `target_thread: Option<String>` (the root thread created for it in the target). |
| `Monos.chats`, `loading_chats` | Keyed by thread session id: `HashMap<i64, Entity<Conversation>>`, holding only loaded threads. `chat_for(mono)` returns the Earlier thread's view (phone and panes, T12). |
| `Monos.inflight`, `routes`, `completion_work`, `failed_reports` | Keyed by thread session id (or `(mono, thread)`). |
| `Roster::of_session`, `is_mono_session`, `app_caller` | Also match thread sessions, through the in-memory map for live threads and the `session_id` index otherwise. |

### 5.3 Data migration

Runs once per Mono at load, when the Mono has no row in `mono_threads` and has not been marked
migrated (setting `mono-threads-migrated:<monoId>`, written in the same transaction as the rows).
Idempotent.

1. If `session_id` is `Some(s)`: insert thread `earlier` (`session_id = s`, author "You",
   excerpt "Earlier conversation", `created_at` = time of the first row or now,
   `last_activity_at` = time of the last row or now, `seen_rows = mono.seen_rows`, `unread` from
   it, `reply_count` = row count, status `done`). An unresolved `unavailable_session` creates no
   thread and keeps today's notice.
2. Outbox messages without `thread` and launches without `thread` belong to Earlier (by the serde
   default, nothing is rewritten).
3. Each entry of `pending_reports` and `quiet_reports` becomes a report thread (source from its
   `**Habit report**` prefix where present, else `workflow` with the name parsed from the text,
   else `habit` with name "Report"), with no session and `unread = 1`; the fields are then emptied.
4. A Mono with no `session_id` gets no rows, only the migrated mark.

Downgrade: an older build still finds `Mono.session_id` and opens the Earlier session; it ignores
the new table. Threads created after the upgrade are invisible to it but remain hidden sessions.
Acceptable, not supported.

### 5.4 No Mono reset

"Reset Mono" is removed entirely (owner decision U4): every thread has its own context and can be
compacted (6.1), so nothing needs a reset. Removed in PR 5:

- The reset dialog and its entry points in the app (`MONOS/reset.rs`: `run_reset`,
  `finish_reset`, `reset_failed`, the `resetting` gate in `ensure_chat` and `dispatch`, the
  "Reset" menu items that open it).
- The app's handler for the phone and web `mono.reset` call (`phone_resets`): it answers with a
  clear error ("Reset was removed: each thread has its own context") instead of resetting. The
  protocol method itself, its passkey ticket check (`CORE/mobile/host.rs:1413`, `:1993`) and the
  phone UI are left to the phone spec (T12).
- `provider_files::rotate` and the provider file cleanup stay: Compact and the 80 percent rotation
  use them.

Deleting a Mono (not a reset) deletes its `mono_threads` rows and every thread session, with the
same steps the deletion uses today for the Mono's session.

## 6. Per-thread dispatch

- **New thread.** `MonoSubmitted` from the main composer creates a session (`db.create` with the
  composer's provider, model, effort and access, title = first 60 chars of the message), an index
  entry with origin `User`, a `Conversation` configured with `configure_mono`, then enqueues the
  message with `thread = Some(id)`. The channel shows the new post at once with status Running.
- **Reply.** `MonoSubmitted` from a thread composer enqueues with that thread. Today's steering
  rules apply per thread.
- **Report thread, first reply.** The session is created then. Before the user's message it gets a
  `mono-system` seed row: "[Report] <author> · <run info>" plus the report body and cards, so the
  provider sees the report as context; the intro (soul, memory, rules) comes as for any new
  session.
- **`dispatch(thread)`** replaces `dispatch(mono)`: each thread has its own `next_message`,
  `inflight` and busy state. Internal messages wait for **their thread** to be idle, not for the
  Mono. There is no cap (T3).
- `chat_changed` runs per thread view: clears that thread's `inflight`, updates `last_reply_ms`,
  `replies`, `failed`, `seen_rows` (when the thread is visible), then `peer_turn_finished` and
  `check_completions` for that thread.
- Each thread keeps its own model, effort and access, saved on its session row as any session.
  New threads take the main composer's current choice.
- Habit and heartbeat runs keep the app-wide "one run at a time" rule of the scheduler
  (`MONOS/scheduler.rs:1565`); that rule is about scheduled runs, not threads.

### 6.1 Compact thread (T8)

1. Enabled when the thread has a session, is idle and has no pending question. Disabled with a
   tooltip otherwise.
2. The app sends an internal, hidden turn to the current provider session: "Summarize this thread
   for yourself so you can continue it in a fresh context: goal, decisions, open items, files and
   sessions involved. Reply with the summary only." The turn's rows are marked hidden and do not
   count as replies.
3. On success: the summary is stored as a `mono-system` row "Thread compacted" (collapsed, the
   summary shown on expand), the provider id is retired with `provider_files::rotate`, and the next
   turn's intro carries the summary in place of `rotation_brief`. The context meter drops.
4. On failure or cancel: nothing changes; a notice "Could not compact the thread" shows in the
   thread.
5. The automatic 80 percent rotation stays unchanged, per thread.
6. The summary turn needs a live provider session. When it is gone (6.2), Compact builds the
   summary from the app's own transcript instead, as in 6.2.

### 6.2 Threads whose provider session is gone (U6)

Claude Code deletes its session files after `cleanupPeriodDays` (about 30 days by default), so
`--resume <provider_id>` (`CORE/provider.rs:1959`) fails for an old thread. Every thread must
still continue:

1. Before a turn, when the thread's `provider_id` is set, the app checks that the provider session
   still exists (the Claude session file under the provider's projects directory, located the same
   way `provider_files` finds it for cleanup; for Codex, the `thread/resume` error). A resume that
   fails with "session not found" counts as missing too, and the turn is retried once as below.
2. When it is missing: the app retires the `provider_id` (`provider_files::rotate`), builds a
   summary **from the app's own transcript** (the thread's saved rows), and starts a fresh provider
   session whose intro carries soul, memory, rules and that summary, then sends the user's message.
3. The summary is produced by a one-shot, text-only call (the `provider::run` path that btw threads
   use, `CONV/btw.rs:675-735`, read-only, no tools) over the transcript clipped to a fixed budget
   (oldest rows dropped first, the root post always kept), with the Compact prompt of 6.1. If that
   call fails, the app falls back to the deterministic `rotation_brief` (`CORE/mono.rs:642-690`), so
   the reply never fails for this reason.
4. A `mono-system` row "Continued in a new context" marks the point in the transcript. No dialog.

## 7. Event routing

| Event | Today | With threads |
|---|---|---|
| User message, main composer | Mono chat | New `User` thread (section 6) |
| User message, thread composer | - | That thread |
| Delegated session completed | `enqueue(mono)` (`host.rs:2463`) | `Launch.thread`; batching by `origin_turn` unchanged, now naturally per thread session |
| Delegated session needs input | `enqueue(mono)` (`needs_input.rs:67`) | `Launch.thread` |
| Choice card answered | Mono chat | Thread that holds the card |
| Browser approval card | All cards in the one chat | Thread whose session id is `PendingApproval.session_id` |
| Habit report | `pending_reports` → `mono_post` | New root thread `Habit · <name>`, run info from `RunningHabit` and `Run` |
| Heartbeat with something to report | same | New root thread `Heartbeat` |
| Heartbeat with nothing to report | deleted | Deleted, no post (T5) |
| Delegated session started by a habit run, completed | habit run chat | Unchanged (habit run session, `each = true`) |
| Workflow summary to `reportTo` and caller Mono | `workflow_post` → `pending_reports` | New root thread `Workflow · <name>` per Mono, run info from the run |
| Workflow question routed to a Mono | - | Unchanged path; lands in the thread whose session asked, else a new root thread `Workflow · <name>` |
| Message from another Mono | target chat | New root thread in the target, origin `Mono`, author = sender Mono name (T21) |
| Reply from the other Mono | sender chat | `PeerMessage.reply_thread` of the sender |
| Remote update result (former `quiet_reports`) | posted quietly | Into the thread that asked for it, else the Earlier thread |
| Phone message (T12) | Mono chat | Earlier thread |
| Launch or message saved before the upgrade | - | `thread = None` → Earlier thread |

Rules:

- A target thread that no longer has a session (impossible by design: threads are never deleted
  and there is no reset, U4) falls back to the Earlier thread, else to a new root thread.
- A routed internal message to a report thread without a session creates the session first (as a
  first reply).
- Peer depth (`host.rs:1955-1957`) counts for any thread session of the sender, not only
  `session_id`. Habit runs and heartbeats still cannot call `monos.send` (`host.rs:482`).
- A routed message marks its thread unread and updates its status; it never creates a root post
  except the cases marked "new root thread" above.

## 8. Mono update queue (T9)

### 8.1 Shape

New `CORE/mono/update_queue.rs`: one queue per Mono id, process-wide registry. A job is a closure
over the Mono's files; jobs run on one worker per Mono, strictly in arrival order. The caller gets
a receiver and waits for its own result (the app tool already runs in `call_work` off the main
thread, so blocking there is fine; the UI sends the job and handles the result in a GPUI task).

### 8.2 What goes through it

- `soul.update`, `memory.add`, `memory.replace`, `memory.remove`, `habits.*`, heartbeat updates,
  workflow definition writes and run records, from any thread or habit run (app tool,
  `MONOS/host.rs:1766-1790`).
- The app UI's memory and soul edits (`MONOS/memory_ui.rs:425`, `:481`) and scheduler writes
  (`habits::update_checked`, `heartbeat::update`).
- Reads stay outside the queue under `FILES_LOCK`.
- The roster and the thread index are not file writes; they stay on the `Monos::save` chain, which
  is already ordered.

### 8.3 Conflicts

- `soul.update` keeps `expectedHash`. In the queue the hash is checked against the file as it is
  when the job runs. A mismatch returns `conflict: soul changed by another thread, read it again`
  and writes nothing (T9).
- `memory.*`, habits and heartbeat keep their read-modify-write per job; inside the queue the
  retry loop never fires, but stays as a guard against writers outside the queue.
- A thread sees another thread's soul or memory change from its next turn, through the
  per-session receipt (`BASE/runtime.rs:547`). No push into a running turn.

### 8.4 Limits

The harness can still edit the files with its own file tools. The rules already steer it to the
app tool; this spec adds one line to the Mono rules: "Other threads of yours may run at the same
time; change soul, memory and habits only through the app tool."

## 9. Browser changes (T10)

### 9.1 Spike (first step of PR 1)

With the real Ardia daemon, two thread sessions of one Mono, each with its own Ardia session:
open a tab in each, then in parallel take screenshots, click and type in both, with both tabs in
the background. Pass: both calls finish correctly and their wall time overlaps. Result written in
the PR description. On failure the browser work stops and the owner is asked (T10).

### 9.2 Gate

- `Inner.run: Mutex<()>` becomes a lock per route (per app session id):
  `runs: Mutex<HashMap<Option<i64>, Arc<Mutex<()>>>>`. Calls in one thread stay strictly
  sequential; threads run in parallel.
- `take_turn` returns `CARD_PENDING` only when a card is pending **for the same session**
  (`ApprovalQueue::has_pending_for(session)` next to `has_pending`, `trust/approval.rs:295`).
- `State.page` becomes per route, like the other per-route state; the module doc (`gate.rs:17-19`)
  is then true.
- A process-wide `TAB_OPEN` mutex wraps `keep_focus` plus `tabs_open` (`upstream.rs:776`), so two
  threads opening tabs at once do not hand focus back to the wrong app.
- `RUN_WAIT` stays 90 s; it now only applies inside one thread.
- `MAX_TABS = 8` stays per conversation, so per thread.

### 9.3 UI

- `browser_approval_refresh` (`MONOS/browser_approval.rs:263-318`) filters cards by
  `PendingApproval.session_id` and pushes each thread's cards into its own thread view; "Working in
  Ardia" is per thread.
- "Stop browser" (`:346-353`) stops the thread's conversation.
- `browser_approval_attach` (`:328`) runs per thread view.
- Deleting a Mono ends the browser conversation of every thread session.

## 10. UI

All copy below is the English UI copy. Layout follows the approved mockup (`docs/superpowers/specs/assets/2026-12-11-mono-chat-threads-mockup.html`; open it in a browser, it is self-contained).

### 10.1 Channel (center column, main window)

- Replaces the Mono chat in `Monos::render` (`MONOS/mod.rs:2426`). The attention views above
  stay.
- Day separators ("Earlier", "Today", "Yesterday", date) by `last_activity_at`. Threads are ordered
  by `last_activity_at`, newest at the bottom, scrolled to the bottom on open; a thread that gets a
  reply or changes status moves to the bottom. This follows the keyset pagination of U5 (13.2).
- The list is virtualized: only visible rows are rendered (13.1).
- Post: 36 px avatar (owner initials; Mono mascot for `Mono` origin; a clock glyph for
  habit/heartbeat/workflow), bold author, time, body. No bubbles. Selected post (thread open) gets
  the selection background.
- Report body: `Ran 20:00 (every 8h), took 12 min · <report>`; workflow `Run #14 finished 15:12
  (started 14:20) · <report>`.
- Thread row under a post that has replies or a status other than Quiet: unread dot, Mono avatar,
  "N replies" / "1 reply", status pill. On hover the row widens into a bordered box with "Last
  reply X ago" and a chevron. Click on the post or the row opens the thread. No hover toolbar.
- Status pills: Running (a turn or a launch of the thread runs), Needs input (a question,
  approval card or needs-input launch of the thread waits), Failed (latest turn failed), Done (idle
  with replies), Quiet (report with no reply). The Earlier thread uses the same rules (T12).
- Failed (U2) is set when a thread's last turn ended in an error: usage limit, provider crash,
  network error. It clears when the next turn of that thread starts.
- Main composer: the Mono composer (attach, model, access, send) with the placeholder "Message <Mono>
  (each message starts a new thread)". It is extracted from `mono_composer_box` (`CONV/mono.rs:1390-1535`)
  into a reusable widget bound to a draft (no session), so the channel and every thread use the
  same code.
- Empty channel: the existing Mono greeting.

### 10.2 Filter bar

- Above the channel, max width of the column: chips All threads / Running `n` / Needs input `n` /
  Unread `n` (one active), the "From" dropdown (All / You / Habit / Heartbeat / Workflow / Other
  Monos), and the search box "Search threads" (T14).
- Chip and From combine with AND; search combines with both. No result: "No threads".
- The filter state is per Mono, kept in memory, reset on restart.
- Chip counts come from indexed counts (13.3), never from the loaded page.
- Search runs off the main thread with FTS5 (13.4); results are paged like the channel. A reply match
  adds one excerpt line with the match highlighted under the post; opening scrolls the thread page
  to that row.

### 10.3 Thread page (`Route::Thread(thread_id)`, right panel)

- New `Route::Thread(String)` in `MONOS/panels.rs` with `key()` and a `route_page` arm; matches in
  `overview.rs` updated. Opening a thread opens the right panel if it was closed.
- Header: "Thread", status pill, Compact icon (tooltip "Compact thread"), close X.
- Body: root post, "N replies" divider, the thread session's transcript in Mono mode (the first
  user row hidden), session and question cards, browser shelf, then the composer right under the
  last reply ("Reply to thread..."). It is the thread's `Conversation` drawn by `render_mono`
  with a thread header mode.
- A report thread without a session shows the root post and the composer only.
- Session card → `Route::Session`; that page header gets "Back to thread" returning to
  `Route::Thread` of the same thread (T17).
- Opening the thread loads its transcript (only then), sets `seen_rows` to the row count and
  `unread = 0`; new rows while the page is visible keep it read.
- `Esc` closes the page (back to the Overview base). `secondary-shift-]` / `secondary-shift-[` open
  the next / previous thread of the current filtered list (T13).

### 10.4 Floating panel (`MONOS/floating.rs`)

- Shows the channel (posts, thread rows, main composer) with a small filter button (chips and From
  in a popover; no search box).
- Clicking a post swaps the panel to the thread: header `<` back, status pill, Compact; then the
  thread page body.
- `Floating.selected` stays the Mono id; a new `thread: Option<String>` remembers the open thread
  across toggles.
- `Esc`: in a thread back to the channel, in the channel close (T16).
- The one-viewport rule (`floating.rs:701-710`) applies per thread `Conversation`: a thread open in
  the floating panel shows `placeholder_surface` in the main window's thread page and the other way
  round.

### 10.5 Sidebar Mono row

- Right side: "N running" in the running color when N > 0, a pink dot when any thread needs input,
  otherwise the unread-threads badge as today's badge (count of unread threads).
- The avatar state comes from the same aggregate as the dock (10.6).

### 10.6 Agent Dock

- `SeatFlags.count` (`MONOS/dock_feed.rs:198`) = number of unread threads (`unread = 1`, counted
  as in 13.3): a thread with a new assistant row since it was last seen, or a report thread never
  opened. Not reduced because the Mono is active; reduced only by opening the thread.
- `waiting` = any thread needs input; `working` = any thread runs; `failed` = any thread's latest
  turn failed and was not opened since. Priority unchanged (waiting > failed > limit > unread).
- A seat click opens the floating panel on the first thread that needs input, if any, else on the
  channel (T16). Hover status stays generic (Agent Dock D9).

### 10.7 Global search and hotkeys

- `search_conversations()` (`MONOS/search.rs`) returns the loaded thread views, and the global
  search also queries the thread FTS (13.4) so unloaded threads are found;
  `open_search_session(session)` resolves the thread through the `session_id` index and opens the
  Mono with `Route::Thread`.
- Per-Mono hotkeys unchanged (toggle the floating panel). The new keys of T13 are app keybindings
  ("Mono: Next thread", "Mono: Previous thread") active in the Mono view and the floating panel.

## 11. Test plan

All tests run on Linux CI (`native.yml`) and in `native-macos.yml`. No sleeps, timers or wall-clock
assertions: time is injected (`now_ms` parameters), async order is driven by channels and GPUI
`TestAppContext::run_until_parked`, keystrokes use `secondary-...`.

### 11.1 Core unit tests (`monocode-core`)

- `mono_threads` schema: created on a fresh native store and on the shared mode's settings
  database; opening twice is a no-op; FTS triggers keep `mono_threads_fts` in sync on insert,
  update and delete.
- Queries: keyset page by `(last_activity_at, id)` returns 100 rows, no duplicates or gaps across
  pages with equal timestamps; counts by status and unread match a brute-force count; `EXPLAIN
  QUERY PLAN` of the page, count and session lookups uses the indexes (no full scan).
- Startup: `running` rows become `done`.
- Migration: Mono with `session_id` → one Earlier row with `seen_rows` copied; run twice →
  unchanged; `pending_reports` and `quiet_reports` → report rows and emptied fields;
  `unavailable_session` → no row; Mono without session → no row, migrated mark set.
- Old JSON: `Message`, `Launch`, `PeerMessage` without the new fields deserialize to `None`.
- Update queue: jobs from several threads run in submission order (a job blocks on a channel the
  test releases); a stale `soul.update` hash returns conflict and leaves the file unchanged; memory
  add from two threads keeps both entries; a panicking job does not stop the next one.
- Gate: two routes hold their run locks at once; same route waits; `CARD_PENDING` only for the
  session with the card; `page` per route; `TAB_OPEN` serializes two opens (driven by channels).
- Compact: summary row and provider id retired on success; nothing changed on failure (fake
  provider).
- Gone provider session (6.2): with a fake provider whose resume fails "not found", the reply
  starts a fresh provider session seeded with the transcript summary; when the summary call fails
  too, `rotation_brief` is used and the reply still goes out.
- Scale (no timing): a store seeded with 100 000 rows for one Mono; page, counts and FTS queries
  return correct results and use the indexes (query plans asserted, never wall time).

### 11.2 Monos tests (`zptah-monos`, GPUI, fake provider)

- Main composer message creates a thread and dispatches into its session only.
- Two threads of one Mono run turns at the same time; an internal message for thread A waits only
  for A.
- Routing table (section 7), one test per row: completion, needs input, choice card, browser card,
  habit report, heartbeat with and without content, workflow summary to `reportTo` and caller,
  peer message and peer reply, legacy launch → Earlier.
- Report thread: no session until the first reply; the seed row precedes the user message.
- Unread: per-thread `seen_rows`; dock count = unread threads; report never opened counts.
- Mono deletion deletes every thread session and its `mono_threads` rows.
- No reset: the app's `mono.reset` handler answers the "Reset was removed" error and changes
  nothing.
- Only threads with a running turn hold a harness process; an idle thread's view can be unloaded
  and is reloaded on reply.
- `app_caller` and `is_mono_session` recognize thread sessions.

### 11.3 View tests (GPUI, Linux)

- Filter chips, From and search combine; counts on the chips.
- Virtualized channel: with 10 000 threads only the visible rows are built; scrolling up loads the
  next page (driven by the test, not by time).
- Clicking a post opens `Route::Thread`; "Back to thread" from `Route::Session`; `Esc` closes.
- `secondary-shift-]` / `[` walk the filtered list.
- Floating panel: channel → thread → `Esc` → channel → `Esc` closes; remembers the thread across
  toggles; dock click opens the needs-input thread.
- Placeholder when the same thread is shown in two windows.

### 11.4 Manual checklist (macOS)

- Ardia spike (9.1) and two threads using the browser at once.
- Migration on a copy of a real data dir; phone still reads and sends to the Earlier thread.
- Reply to a thread older than the provider's cleanup period (6.2).

## 12. PR breakdown

A hidden setting `monos.threads` (default off) gates the user-visible switch until PR 3, so main
stays releasable. Each PR follows "Developing the native app" (one test pass per task, `cargo fmt`,
`cargo nclippy`, related tests only).

| PR | Scope | Depends on |
|---|---|---|
| 1 | Ardia spike (9.1, result in the PR). Core: `mono_threads` table, indexes and FTS with its schema migration, paging and count queries (13.2, 13.3), struct changes of 5.2, data migration (runs always, harmless), update queue (section 8), browser gate per route, per-session cards, `page` per route, `TAB_OPEN` (9.2). Tests 11.1. | - |
| 2 | Per-thread dispatch (section 6 without Compact and 6.2), `chats` keyed by session and loaded on demand, virtualized and paged channel view, filter bar with chips and From, thread page `Route::Thread`, extracted composer, per-thread unread, browser UI per thread (9.3). Behind the flag. Tests 11.2 dispatch and unread parts, 11.3 channel parts. | 1 |
| 3 | Async routing (section 7): launches, needs input, cards, peers, reports and workflow summaries as root threads, phone interim rule. Flag on by default. Tests 11.2 routing. | 2 |
| 4 | Floating panel, sidebar row, Agent Dock aggregate, thread search and global search, `secondary-shift-]/[`. Tests 11.3 remaining. | 3 |
| 5 | Compact thread (6.1), gone provider sessions (6.2), Mono rule line (8.4), removal of "Reset Mono" (5.4: `MONOS/reset.rs`, its menu items and dialog, the `resetting` gates, the app's `mono.reset` handler answering an error), removal of the flag and of `pending_reports`/`quiet_reports`, polish. | 4 |

## 13. Scale (U5)

Target: one Mono with up to a million threads stays fast to open, scroll, filter and search, and
costs nothing for threads that are idle.

### 13.1 Virtualized channel

The channel (and the floating panel's channel) renders only the rows in the viewport plus a small
overscan, with GPUI's `uniform_list` or `list` state and measured heights cached per thread id.
Off-screen rows are not built. The loaded pages are the only data in memory.

### 13.2 Keyset pagination

- Pages of 100 threads, ordered by `(last_activity_at DESC, id DESC)`, using the
  `mono_threads_activity` index:
  `SELECT ... FROM mono_threads WHERE mono_id = ?1 AND (last_activity_at, id) < (?2, ?3)
   ORDER BY last_activity_at DESC, id DESC LIMIT 100`.
- The first page loads when the Mono opens; scrolling up to the top of the loaded range loads the
  next older page. No `OFFSET`.
- A filter (chip, From) adds its predicate (`status = ?`, `unread = 1`, `source = ?`) to the same
  keyset query; `(mono_id, status)` and the partial `unread` index serve it.
- Live changes (a new thread, a reply, a status change) update the row and move it to the newest
  end of the loaded list without reloading pages.

### 13.3 Counts

Running, Needs input, Unread and Failed counts are never computed by scanning threads in memory.
They come from `SELECT status, COUNT(*) FROM mono_threads WHERE mono_id = ? GROUP BY status` and
`SELECT COUNT(*) ... WHERE mono_id = ? AND unread = 1`, both index-only. The results are cached
per Mono as `ThreadCounts` and adjusted in memory on every status or unread change, so the
queries run only on open and after a migration. The sidebar, chips and Agent Dock read the cache.

### 13.4 Search (FTS5)

- Root posts: `mono_threads_fts` (5.1), trigram tokenizer, case-insensitive.
- Replies: the existing disposable search cache (`CORE/search/index.rs`, a separate
  `<db>.search.sqlite3` with `rows_fts`, FTS5 trigram, `:146-175`) gains the thread's `mono_id`
  and `thread_id` on its `docs` rows, so a thread search is one FTS query filtered by Mono. The
  indexer must include thread sessions (they are hidden sessions; verify in PR 4 that the indexer
  does not skip them). Its version stamp is bumped, so the cache rebuilds once.
- The two result sets are merged by thread id, ranked by `bm25` then `last_activity_at`, and paged
  like the channel.

### 13.5 Session lookups

- `session_id → thread` uses the unique partial index `mono_threads_session`.
- The sidebar and session lists hide thread sessions with one `NOT EXISTS (SELECT 1 FROM
  mono_threads WHERE session_id = ...)` filter (or an equivalent set lookup per page), not a list
  held in memory.

### 13.6 Processes and memory

- Only a thread with a running turn holds a harness process. An idle thread holds no process, no
  CPU and no transcript in memory beyond what an open view shows; its next reply resumes the
  provider session (`--resume`), or starts a fresh one as in 6.2.
- A thread's `Conversation` entity exists only while the thread is open in a view, running, or
  waiting for input. Others are dropped and rebuilt from the store on demand.

## 14. Risks

- **Ardia parallelism** is read from code only; the spike decides (T10).
- **Cost:** with no thread limit (T3), many parallel threads mean parallel provider usage; usage
  limits surface per thread as today's notice.
- **Direct file edits** by the harness bypass the queue (8.4).
- **One-viewport rule:** more `Conversation` entities, more placeholder cases; covered by 11.3.
- **Phone interim (T12):** the phone sees only the Earlier thread until the phone spec lands.
- **Many hidden sessions:** each thread is a session row. Thread sessions are **not** added to
  `Roster.hidden_sessions` (a JSON list saved whole; it cannot hold a million ids); sidebar and
  session lists hide them through the `mono_threads.session_id` index (13.5).
- **Gone provider sessions:** a summary from the app's transcript loses detail compared with the
  provider's own session (6.2).

## 15. Open items

All resolved on 2026-12-12:

- T21 confirmed (U1).
- The "Failed" pill stays (U2).
- `monos.threads` flag until PR 3 confirmed; storage is the `mono_threads` table, not a setting
  key (U3).
- There is no Mono reset at all; it is removed (U4).

Phone and web (T12) and the Chief (T11) are separate specs.

## 16. Future work

- **Retention and cleanup (U7).** Not in this spec. Measured on the owner's real database: a Mono
  exchange is about 15 to 25 KB, an average session transcript about 104 KB (max 6.4 MB). At 500
  threads a month that is about 50 to 125 MB a month of transcripts plus 30 to 50 percent for FTS,
  about 1 to 2 GB a year in total, which SQLite handles with the indexes and paging of section 13.
- A possible later step: trim tool output from the transcripts of old threads and keep the chat
  text, so old threads stay readable and continuable (6.2) at a fraction of the size.
