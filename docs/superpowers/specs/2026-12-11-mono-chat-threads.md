# Mono chat threads: Single and Threads chat types, and Clone Mono - design

Status: design spec, not scheduled. Date: 2026-12-11, revised 2026-12-12. Native GPUI app only
(the Tauri app is archived). Source: the owner's brief, the approved HTML mockup
(`docs/superpowers/specs/assets/2026-12-11-mono-chat-threads-mockup.html`), a read-only
feasibility session on Ardia, the owner's answers to the interview of 2026-12-11 (T1 to T22), the
follow-up decisions U1 to U7 (after review of #253) and the change of direction V1 to V6 (after
review of #254). Where a V decision changes a T or U decision, the V decision wins and the older
row says so. All final. No code.
`file:line` citations are of `main` at `f4b43b5c`. Abbreviations: `CORE` = `crates/monocode-core/src`,
`MONOS` = `crates/zptah-monos/src/monos`, `CONV` = `crates/zptah-conversation/src/conversation`,
`BASE` = `crates/zptah-base/src`, `SHELL` = `crates/zptah-shell/src/shell`.

## Decisions from the owner (2026-12-11)

| # | Decision |
|---|---|
| T1 | (Threads Monos only, V1.) The main Mono chat becomes a **channel** of root posts. Every message sent from the main composer starts a new thread; the Mono replies only inside that thread. |
| T2 | Each thread is its own harness session, independent of the others: a thread knows nothing about other threads (shared memory and soul aside). Threads of one Mono run in parallel. |
| T3 | **No limit** on concurrently running threads, per Mono or app-wide. Every thread runs as soon as it has work. |
| T4 | Habit, heartbeat and workflow reports each create a new root post named by source only (`Habit · <name>`, `Heartbeat`, `Workflow · <name>`; never the Mono's name) with run time info. Opening a report shows it; the first reply starts a thread session seeded with that report. |
| T5 | A heartbeat with nothing to report creates **no** root post (today's `discard_quiet_heartbeat` stays). |
| T6 | Async events go to the thread that caused them: delegated session completions and "needs input" go to the thread that started the session; a Mono-to-Mono reply goes to the thread that sent the message. |
| T7 | Replaced by V4: there is no "Earlier conversation" migration. Existing Monos stay Single and their session becomes their one permanent thread. |
| T8 | (Threads Monos.) No per-thread reset, rename, open in tab, copy link or archive. Instead a **Compact thread** action: the Mono writes a summary of the thread in its current provider session, then the thread continues in a fresh provider session that starts from that summary (soul and memory included). The automatic 80 percent rotation stays, per thread. |
| T9 | Mono state writes (soul, memory, habits, heartbeat, workflows) go through one FIFO queue per Mono: first in, first written, later writes wait. A `soul.update` whose `expectedHash` is stale is **rejected** with a conflict; it is never applied over another thread's change. |
| T10 | Browser (Ardia): lock per conversation (thread session) instead of per Mono; an approval card blocks only its own thread; a small process-wide lock around `keep_focus` plus `tabs_open`. A spike with the real Ardia daemon is the first step of PR 1, for confirmation only. If it fails, the browser part stops and the owner is asked; there is no planned fallback. |
| T11 | The Chief is **out of scope** and is always Single (V2). Threads for the Chief get their own spec. |
| T12 | Phone and web companion and the Host protocol are **out of scope**; they get their own spec. Revised by V4: Single Monos keep working on the phone unchanged (`Mono.session_id` is their permanent thread's session); Threads Monos are not supported on the phone in this spec (section 15). |
| T13 | Hotkeys: the per-Mono global hotkeys (`ctrl-alt-1..9` by default) keep toggling the floating panel. `Esc` in the thread page closes it. `secondary-shift-]` and `secondary-shift-[` go to the next and previous thread of the filtered list. No new global hotkey. |
| T14 | Thread search: case-insensitive text match over root posts and all replies of the open Mono's threads; filters the channel and combines with the chips and "From"; a thread that matches in a reply shows one highlighted excerpt line; opening it scrolls to the matching reply. Only the saved local transcript; not across Monos, not inside delegated sessions. Each thread also appears in the app's global search, and opening that hit opens that thread. |
| T15 | Agent Dock and sidebar: the seat badge counts **unread threads** (not rows). Seat state is derived from all threads: waiting if any thread needs input, working if any runs, failed if a thread's latest turn failed; priority stays waiting > failed > limit > unread. The sidebar row shows "N running" and a pink dot when a thread needs input. A new report root post that nobody opened counts as unread. |
| T16 | Floating panel (440 px): opens on the channel (root posts and main composer, a small filter button instead of the filter bar). Clicking a post swaps the panel to the thread (header with `<` back, Compact, status). The hotkey toggles the panel, which remembers the open thread. `Esc` in a thread goes back to the channel; in the channel it closes the panel. A dock click on a Mono with a thread that needs input opens that thread directly. |
| T17 | The thread is a new page `Route::Thread` of the Mono details panel on the right (shared with Overview, Sessions, Habits, Documents, Changes, Activity). Opening a session card from a thread opens `Route::Session`, whose header gets "Back to thread". |
| T18 | UI per the approved mockup: tab bar, sidebar with Monos, center column and composer unchanged. Slack-like posts (avatar, name, time, text, no bubbles); under a post with replies a compact row (Mono avatar, "N replies" link, status pill, unread dot) that on hover expands into a bordered box with "Last reply X ago" and a chevron; no hover toolbar. |
| T19 | Thread page: header "Thread" + the thread's account in small type (`Thread · dat`) + status pill + Compact icon + close X; root post, "N replies" divider, replies, session and question cards, then the composer right under the last reply. The thread composer is the Mono composer (attach, model picker with the account as its first row, permission mode, send). |
| T20 | Filter bar above the channel: chips All threads / Running / Needs input / Unread, a "From" dropdown (All / You / Habit / Heartbeat / Workflow / Other Monos) combinable with the chips, and a search box (T14). |
| T21 | Confirmed (U1). A message from another Mono (not a reply) creates a root post in the target's channel named after the sending Mono, filtered under "From: Other Monos". |
| T22 | Native desktop app only. Tests pass on Linux CI and the macOS workflow, with no timing-dependent tests. |

## Follow-up decisions from the owner (2026-12-12)

| # | Decision | Where |
|---|---|---|
| U1 | T21 confirmed: a message from another Mono creates a new root post in the receiving Mono's channel. | 7 |
| U2 | Keep the "Failed" pill: shown when a thread's last turn failed (usage limit, provider crash, network), so the user sees which thread failed. The Agent Dock's failed dot stays. | 10.1, 10.6 |
| U3 | (The flag part is replaced by V4: no `monos.threads` flag.) Threads live in their own SQLite table `mono_threads` (not a JSON setting key), with indexes on `(mono_id, last_activity_at)` and `(mono_id, status)`. Transcripts stay in the existing session storage and load only when a thread opens. A schema migration adds the table. | 5.1 |
| U4 | Revised by V5: Threads Monos have no reset (Compact per thread); Single Monos keep today's reset. `MONOS/reset.rs` stays, scoped to Single. | 5.4 |
| U5 | Scale: design for a Mono with up to a million threads (virtualized channel list, keyset pagination by `last_activity_at`, indexed counts, FTS5 search, only running threads hold a harness process). | 14 |
| U6 | A thread whose provider session file is gone (Claude Code deletes sessions after `cleanupPeriodDays`, about 30 days) continues transparently: on reply the app starts a fresh provider session seeded with a summary built from the app's own transcript (the Compact mechanism), so every thread can always continue. | 6.2 |
| U7 | Retention and cleanup are deferred (future work, section 18). Size estimate from the owner's real database: a Mono exchange is about 15 to 25 KB, an average session transcript about 104 KB (max 6.4 MB); at 500 threads a month that is about 50 to 125 MB a month of transcripts plus 30 to 50 percent for FTS, about 1 to 2 GB a year in total, fine for SQLite with indexes and paging. | 18 |

## Change of direction (2026-12-12, after review of #254)

| # | Decision | Where |
|---|---|---|
| V1 | Threads are optional. Each Mono has a fixed **chat type**: Single (today's behaviour) or Threads. A Mono's type never changes after creation (no switching, it is risky). | 5.1, 5.2 |
| V2 | Settings > Monos gets "Chat type for new Monos: Single / Threads", default Single. A Mono created after the setting changes gets that type. All existing Monos are Single. The Chief is always Single. Each Mono's page shows its type read-only. | 10.8 |
| V3 | Both types run side by side with **one code path**. A Single Mono is a Mono with exactly one permanent thread: same `mono_threads` data model, same dispatch, routing, per-conversation browser lock and update queue. Only the UI differs: Single shows today's chat, Threads shows the channel and the thread page. No second implementation. | 4, 5, 6, 7, 10 |
| V4 | No hidden flag `monos.threads`: the default type Single keeps main releasable. No "Earlier conversation" migration: existing Monos stay Single and their current session becomes their one permanent thread. Phone and web keep working for Single Monos unchanged; for Threads Monos the phone stays out of scope. | 5.3, 13, 15 |
| V5 | Reset per type: Threads Monos have no reset (Compact per thread); Single Monos keep the existing reset (their context fills up over time). `MONOS/reset.rs` stays, scoped to Single. | 5.4 |
| V6 | New feature **Clone Mono** (section 11). Copies soul, memory, habits, heartbeat config, browser settings (Ardia profile, rules, level), harness, model, effort and account, assigned projects and the settings for sessions it starts. Does not copy sub-sessions, documents and artifacts, transcripts and threads, the chat type (the clone takes the current "Chat type for new Monos", so cloning is how a user gets a Threads version of a Single Mono) or the hotkey. Name defaults to "<name> (copy)", editable in the dialog. Cloned habits and heartbeat start **paused**. Workflows whose `reportTo` is the original stay unchanged. The memory copy goes through the update queue and file locks. Its own small PR that can land early. | 11, 13 |

## 1. Goals

1. One Mono can work on several unrelated topics at once, each in its own context, without the
   topics leaking into each other.
2. The owner sees at a glance which topics run, wait for them or are done, and opens any one in one
   click.
3. Background reports (habits, heartbeats, workflows) stop interleaving with the owner's
   conversations; each is a post that can be discussed on its own.
4. Async results land where the work was asked for.
5. Parallel threads never lose a write to the Mono's soul, memory or schedules.
6. Existing Monos, their history and the phone keep working unchanged (they stay Single, V4).
7. Threads are opt-in per Mono, with one implementation behind both chat types (V3).
8. A user can make a variant of a Mono, including a Threads version of a Single one, in one step
   (Clone Mono, V6).

## 2. Non-goals

- Phone and web companion UI and the Host protocol (T12). Threads Monos on the phone (V4).
- Changing a Mono's chat type after creation (V1). Cloning is the way to a Threads version.
- The Chief (T11).
- A limit or queue on running threads (T3).
- Per-thread reset, rename, open in tab, copy link, archive, delete (T8), and a reset of a
  Threads Mono (V5).
- Retention, cleanup or trimming of old threads (U7, section 18).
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
Mono "7 bò" (chat type: Threads)
 ├─ channel (mono_threads rows, newest activity at the bottom)
 │   ├─ Thread "Release 0.3.5 tonight?"     source=you       session=S1   (running)
 │   ├─ Thread "Habit · Review open PRs"    source=habit     session=None until first reply
 │   └─ Thread "Workflow · Ticket pipeline" source=workflow  session=S2
 └─ shared: soul, memory, habits, heartbeat, workflows  (written through the update queue)

Mono "Old helper" (chat type: Single)
 └─ one permanent thread                     source=single    session=Mono.session_id
    (today's chat UI; every event lands here)
```

A thread is a pair: a `mono_threads` row and, once it has been used, one app session row with its
own `Conversation`, provider session, outbox, browser conversation and unread mark. Every per-Mono
structure of section 3 that means "the chat" becomes per thread.

**One code path (V3).** Every Mono, of either type, goes through the same thread model. The only
type-dependent code is one function, `resolve_target(mono, event) -> ThreadId`:

- **Single:** always the permanent thread.
- **Threads:** the rules of section 7 (an existing thread, or a new root thread).

Everything after the target is resolved (dispatch, routing, unread, status, browser lock, update
queue, gone-session recovery) is the same code for both types. The UI picks a surface by type
(section 10): Single renders the permanent thread's `Conversation` exactly as today's Mono chat;
Threads renders the channel and the thread page.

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
  seq INTEGER PRIMARY KEY,             -- rowid alias: the stable key the FTS table points at
  id TEXT NOT NULL UNIQUE,             -- uuid v4, stable, the key everything else uses
  mono_id TEXT NOT NULL,
  source TEXT NOT NULL,                -- 'single' | 'you' | 'habit' | 'heartbeat' | 'workflow' | 'mono'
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
CREATE UNIQUE INDEX IF NOT EXISTS mono_threads_single ON mono_threads(mono_id) WHERE source = 'single';
CREATE VIRTUAL TABLE IF NOT EXISTS mono_threads_fts USING fts5(
  root_excerpt, content='mono_threads', content_rowid='seq', tokenize='trigram case_sensitive 0'
);
-- plus insert, update and delete triggers that keep mono_threads_fts in sync (they use `seq`,
-- and the delete and update ones use the FTS 'delete' command for an external-content table)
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
  shared mode) and load only when a thread is opened or routed to (section 14).
- In memory, `Monos` keeps only the **loaded page** of each Mono's channel, the **live** threads
  (running, needs input, open in a view) and a reverse map `session_id → (mono, thread)` for those.
  Lookups of other sessions go through the unique `session_id` index.
- The root post of a `you` thread is the first user message; the transcript keeps it as its first
  row and the thread page hides that row because it draws the root post itself.
- Thread sessions are hidden from the sidebar and session lists, but **not** through
  `Roster.hidden_sessions` (a JSON list in the roster blob, saved whole): the lists consult the
  `mono_threads.session_id` index instead (14.5). A Single Mono's session stays in
  `hidden_sessions` as today.
- **Single Monos** have exactly one row, `source = 'single'`, created with the Mono (or by the
  migration of 5.3) and never deleted while the Mono exists. Its `session_id` always equals
  `Mono.session_id`; when today's `ensure_chat` creates or replaces the session (first use, reset),
  it updates both in the same save. Its `status`, `unread` and `seen_rows` drive the sidebar and
  the Agent Dock exactly like a thread's.
- Writes go through one ordered writer per store (a task chain like `Monos::save`,
  `MONOS/mod.rs:1161-1210`), so a status change never lands before the row's insert.

New Rust types in `CORE/mono/threads.rs`: `MonoThread` (one row), `ThreadSource`, `ThreadStatus`,
`RunInfo {started_ms, finished_ms, schedule, run_number}` (inside `root_body`), a `ThreadPage`
cursor `(last_activity_at, id)` and a `ThreadCounts {running, needs_input, unread, failed}`.

### 5.2 Changes to existing structs

| Field | Change |
|---|---|
| `Mono.chat_type` (new) | `ChatType { Single, Threads }`, serde default `Single`, so every saved Mono reads as Single (V4). Set once in `Roster::create` and the clone (section 11) from the "Chat type for new Monos" setting; no code path changes it afterwards. Added to the identity fields reconciled from the desktop preference (`CORE/mono/desktop.rs:9-31`) so it is never lost there. |
| `Mono.heartbeat_paused` (new) | `bool`, default false. A paused heartbeat keeps `heartbeat_minutes` but is not scheduled. Set by the clone (V6); the Mono's heartbeat setting gets a Resume control. |
| `Mono.chat_defaults` (new) | `Option<ChatDefaults { harness, model, effort, account, access }>` (every part optional; `access` has a serde default, so rosters saved without it load). **Single:** used once, for the Mono's first session, instead of today's defaults; set by the clone (V6); `access` stays unset (Auto, as today) when the source is a Single Mono, and a clone of a Threads Mono carries the source's access (its Mono-level value). **Threads:** the Mono's own chat settings, kept for good. They are edited in the Mono's settings page (Model, Effort, Account, Permissions rows) and in the channel's main composer (what is picked there is the Mono's). A new thread (a message, a report thread's first reply or a run thread) starts with these values as they are at that moment and keeps its own from then on (6.3). |
| `Mono.session_id` | Single: the permanent thread's session, as today (phone, reset). Threads: always None. |
| `Mono.outbox: Vec<Message>` | `Message` gets `thread: Option<String>`; None resolves through `resolve_target` (the permanent thread for Single). |
| `Mono.pending_reports`, `quiet_reports` | Single: unchanged, posted into the permanent thread as today (`mono_post`). Threads: never used; reports become root threads (section 7). |
| `Mono.seen_rows` | Single: kept, equal to the permanent thread's `seen_rows` (phone). Threads: unused. |
| `Launch` | New `thread: Option<String>`; None resolves through `resolve_target`. `origin_turn` keeps its encoding; the caller session in its high bits is a thread session. |
| `PeerMessage` | New `reply_thread: Option<String>` (the sender's thread) and `target_thread: Option<String>` (the root thread created for it in the target). |
| `Monos.chats`, `loading_chats` | Keyed by thread session id: `HashMap<i64, Entity<Conversation>>`, holding only loaded threads. `chat_for(mono)` returns the permanent thread's view for a Single Mono (phone and panes) and None for a Threads Mono. |
| `Monos.inflight`, `routes`, `completion_work`, `failed_reports` | Keyed by thread session id (or `(mono, thread)`). |
| `Roster::of_session`, `is_mono_session`, `app_caller` | Also match thread sessions, through the in-memory map for live threads and the `session_id` index otherwise. |

### 5.3 Data migration

There is no "Earlier conversation" migration (V4). Existing Monos stay Single:

1. The schema migration of 5.1 creates the table.
2. At load, each Mono without a `chat_type` in its saved JSON reads as Single (serde default).
3. Each Single Mono that has no `single` row gets one, with `session_id = Mono.session_id` (None
   when it has no session yet), `seen_rows = Mono.seen_rows`, status `done`. Idempotent: the
   unique index `mono_threads_single` finds the row on the next load.
4. Nothing else changes: outbox, launches (`thread = None` resolves to the permanent thread),
   reports and the phone keep working as today.

Downgrade: an older build ignores `chat_type`, `heartbeat_paused`, `chat_defaults` and the table.
A Single Mono works as before. A Threads Mono shows as a Mono without a session (an empty chat);
its threads stay as hidden sessions. Acceptable, not supported.

### 5.4 Reset (V5)

- **Single Monos keep today's reset** (`MONOS/reset.rs`, the "Reset conversation" setting at
  `MONOS/panels.rs:1773`, the phone and web `mono.reset`). `finish_reset` additionally points the
  permanent thread's `session_id` at the new session and resets its `seen_rows`, `unread` and
  `status`, in the same save as `Mono.session_id`.
- **Threads Monos have no reset.** The "Reset conversation" setting is not shown for them; each
  thread can be compacted (6.1). A `mono.reset` from the phone or web for a Threads Mono answers
  the error "This Mono uses threads and has no reset" and changes nothing.
- `provider_files::rotate` and the provider file cleanup stay for both types (reset, Compact,
  80 percent rotation).

Deleting a Mono deletes its `mono_threads` rows and every thread session, with the same steps the
deletion uses today for the Mono's session (`MONOS/files.rs:256`).

## 6. Per-thread dispatch

The rules below are the same code for both types (V3). A Single Mono simply never creates a
second thread: its composer's `MonoSubmitted` resolves to the permanent thread, so it behaves as
today (one turn at a time, steering, internal messages wait for idle).

- **New thread (Threads only).** `MonoSubmitted` from the main composer creates a session (`db.create` with the
  composer's provider, model, effort and access, title = first 60 chars of the message), an index
  entry with origin `User`, a `Conversation` configured with `configure_mono`, then enqueues the
  message with `thread = Some(id)`. The channel shows the new post at once with status Running.
- **Reply.** `MonoSubmitted` from a thread composer enqueues with that thread. Today's steering
  rules apply per thread.
- **Report thread, first reply (Threads only).** The session is created then. Before the user's message it gets a
  `mono-system` seed row: "[Report] <author> · <run info>" plus the report body and cards, so the
  provider sees the report as context; the intro (soul, memory, rules) comes as for any new
  session.
- **`dispatch(thread)`** replaces `dispatch(mono)`: each thread has its own `next_message`,
  `inflight` and busy state. Internal messages wait for **their thread** to be idle, not for the
  Mono. There is no cap (T3).
- `chat_changed` runs per thread view: clears that thread's `inflight`, updates `last_reply_ms`,
  `replies`, `failed`, `seen_rows` (when the thread is visible), then `peer_turn_finished` and
  `check_completions` for that thread.
- Each thread keeps its own model, effort, access and account, saved on its session as any session
  (6.3). New threads take the Mono's values as they are at that moment.
- Habit and heartbeat runs keep the app-wide "one run at a time" rule of the scheduler
  (`MONOS/scheduler.rs:1565`); that rule is about scheduled runs, not threads.

### 6.1 Compact thread (T8, Threads Monos)

Shown only in the Threads UI. The mechanism is shared code; a Single Mono keeps its reset (5.4)
and the automatic rotation, and uses the same summary code for 6.2.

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


### 6.2 Threads whose provider session is gone (U6, both types)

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

### 6.3 Model, effort, access and account of a Threads Mono

The Mono has its own model, effort, access and account (`Mono.chat_defaults`, 5.2). A thread has its
own too, and the two only meet when a thread is created.

- **New thread.** A user message, a report thread's first reply and a run thread are created with the
  Mono's values at that moment. The main composer shows the Mono's values and a message from it
  starts its thread with them.
- **Inside a thread** the user changes model, effort, access and account in the thread composer
  (thread page and floating panel). That changes this thread only, from its next turn: never the
  Mono, never another thread. A model, effort or access pick applies to the thread's next turn (a
  turn that runs keeps what it started with). An account pick is refused while a turn runs or an
  account switch is moving the thread (`mono_settled`, `account_switching`).
- **Changing the Mono** (its settings page, or the main composer, whose picks are the Mono's) affects
  only threads created afterwards and the main composers. A thread that exists, idle or running,
  is never touched. There is no revision, no "missed change" and no catching up on the next turn.
- **Settings page.** The Model, Effort, Account and Permissions rows of a Threads Mono read and write
  the Mono's values and show them with no thread loaded. Fast, Thinking, the service tier and the
  provider's own controls are not Mono values: they are picked in each thread's composer, and an effort
  picked in the settings page does not touch the effort the app remembers for the provider.
- **Account row.** The first row of the model picker menu of a Threads Mono's composers (thread page,
  floating thread view, main composer) is `Account <label>` with the provider's accounts as its submenu.
  It is offered when the provider has more than one account. In a thread it applies to that thread
  for its next turn; in the main composer it is the Mono's account. A Single chat has no such row.
- **Switch account.** When a thread's message failed on an account error (the organization refused the
  account, its sign-in is missing or expired, its usage limit is reached) the failed message shows
  `Retry  Switch account  Discard`, and Switch account only when the thread has at least two accounts to
  choose from (the picker row's rule). Switch account opens the same account list over the model pill;
  picking an account does not retry: the message stays failed until the user clicks Retry, which then
  runs on the thread's new account. A failure of another thread is never retried by it.
- **Usage-limit banner.** In a Threads Mono's thread the banner's "Choose another account" switches
  only that thread's account and lifts the limit hold, like Switch account above. It does not resend:
  the user presses Retry. A Single chat keeps the banner's resume on the new account.
- **Reply composers.** A reply composer (thread page, floating thread view) is one draft per place,
  shared by the report threads shown there, so its picks are kept per thread. When it shows a thread
  it takes that thread's own pick, or else the Mono's current values; an untouched one follows a
  change of the Mono. A pick made in it is stored for the thread it was made for (the store setting
  `mono-thread-choice:{thread id}`), so it never reaches another thread, survives changes of the Mono
  and a restart, and is removed once the thread has its session. The thread's first reply starts its
  session from that pick, or from the Mono's values when there is none.
- **Provider session.** Switching a thread's account does not move its provider session. The session is
  not found under the new account, so the next turn takes the gone-session path (6.2): it continues
  in a new context from a summary of the saved transcript (a "Continued in a new context" card) instead
  of failing.

## 7. Event routing

For a **Single** Mono every row below resolves to its permanent thread, and reports are posted
into it as today (`pending_reports` and `mono_post`). The "With threads" column is the
`resolve_target` rule for a **Threads** Mono.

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
| Remote update result (former `quiet_reports`) | posted quietly | Into the thread that asked for it, else a new root thread |
| Phone message | Mono chat | Not supported for a Threads Mono (section 15): answered with "Open this Mono on the desktop" |
| Launch or message saved before the upgrade | - | Only Single Monos have them; they resolve to the permanent thread |

Rules:

- A target thread that no longer exists (impossible by design: threads are never deleted, and a
  Threads Mono has no reset) falls back to a new root thread.
- A routed internal message to a report thread without a session creates the session first (as a
  first reply).
- A peer reply goes to the sender's `reply_thread`; for a Single sender that is its permanent
  thread. A message from a Single Mono to a Threads Mono creates a root thread in the target as
  any peer message.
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

The surface depends on the Mono's chat type (V3):

- **Single:** exactly today's Mono chat (`render_mono`, today's composer, floating panel and
  hotkey behaviour), drawing its permanent thread's `Conversation`. No channel, filter bar, thread
  page or Compact. The sidebar row, Agent Dock and global search read the permanent thread's row
  the same way as a Threads Mono's rows (10.5 to 10.7), so their numbers match today's.
- **Threads:** sections 10.1 to 10.4.

### 10.1 Channel (Threads, center column, main window)

- Replaces the Mono chat in `Monos::render` (`MONOS/mod.rs:2426`). The attention views above
  stay.
- Day separators ("Earlier", "Today", "Yesterday", date) by `last_activity_at`. Threads are ordered
  by `last_activity_at`, newest at the bottom, scrolled to the bottom on open; a thread that gets a
  reply or changes status moves to the bottom. This follows the keyset pagination of U5 (14.2).
- The list is virtualized: only visible rows are rendered (14.1).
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
  with replies), Quiet (report with no reply).
- Failed (U2) is set when a thread's last turn ended in an error: usage limit, provider crash,
  network error. It clears when the next turn of that thread starts.
- Main composer: the Mono composer (attach, model, access, send) with the placeholder "Message <Mono>
  (each message starts a new thread)". It is extracted from `mono_composer_box` (`CONV/mono.rs:1390-1535`)
  into a reusable widget bound to a draft (no session), so the channel and every thread use the
  same code. The main composer shows the Mono's own model, effort, access and account (6.3) and
  what is picked in it is the Mono's. Its model picker menu starts with the `Account <label>` row
  (submenu: the provider's accounts), shown when the provider has more than one account. A reply
  composer of a report thread without a session is that thread's own: its picks are not the Mono's.
- Empty channel: the existing Mono greeting.

### 10.2 Filter bar (Threads)

- Above the channel, max width of the column: chips All threads / Running `n` / Needs input `n` /
  Unread `n` (one active), the "From" dropdown (All / You / Habit / Heartbeat / Workflow / Other
  Monos), and the search box "Search threads" (T14).
- Chip and From combine with AND; search combines with both. No result: "No threads".
- The filter state is per Mono, kept in memory, reset on restart.
- Chip counts come from indexed counts (14.3), never from the loaded page.
- Search runs off the main thread with FTS5 (14.4); results are paged like the channel. A reply match
  adds one excerpt line with the match highlighted under the post; opening scrolls the thread page
  to that row.

### 10.3 Thread page (Threads, `Route::Thread(thread_id)`, right panel)

- New `Route::Thread(String)` in `MONOS/panels.rs` with `key()` and a `route_page` arm; matches in
  `overview.rs` updated. Opening a thread opens the right panel if it was closed.
- Header: "Thread", the account the thread runs on in small muted type (`Thread · dat`, shown when
  the provider has more than one account), status pill, Compact icon (tooltip "Compact thread"),
  close X. The floating panel's thread view has the same header with `<` instead of the X.
- Composer: the thread's own model, effort, access and account. The model picker menu starts with the
  `Account <label>` row; picking an account applies to this thread's next turn only and is refused
  while a turn runs (6.3). A message that failed on an account error shows `Retry  Switch account  Discard`
  (Switch account with at least two accounts); Switch account opens the account list over the model
  pill, and Retry is an explicit click afterwards.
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

Single: unchanged. Threads:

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

- Both types. For a Single Mono N is 0 or 1.
- Right side: "N running" in the running color when N > 0, a pink dot when any thread needs input,
  otherwise the unread-threads badge as today's badge (count of unread threads).
- The avatar state comes from the same aggregate as the dock (10.6).

### 10.6 Agent Dock

- `SeatFlags.count` (`MONOS/dock_feed.rs:198`) = number of unread threads (`unread = 1`, counted
  as in 14.3): a thread with a new assistant row since it was last seen, or a report thread never
  opened. Not reduced because the Mono is active; reduced only by opening the thread.
- `waiting` = any thread needs input; `working` = any thread runs; `failed` = any thread's latest
  turn failed and was not opened since. Priority unchanged (waiting > failed > limit > unread).
- A seat click opens the floating panel on the first thread that needs input, if any, else on the
  channel (T16). Hover status stays generic (Agent Dock D9).

### 10.7 Global search and hotkeys

- `search_conversations()` (`MONOS/search.rs`) returns the loaded thread views, and the global
  search also queries the thread FTS (14.4) so unloaded threads are found;
  `open_search_session(session)` resolves the thread through the `session_id` index and opens the
  Mono with `Route::Thread`.
- Per-Mono hotkeys unchanged (toggle the floating panel). The new keys of T13 are app keybindings
  ("Mono: Next thread", "Mono: Previous thread") active in the Mono view and the floating panel.

### 10.8 Settings > Monos and the Mono's chat type (V2)

- **Settings > Monos** (`Section::Monos`, `crates/zptah-settings/src/settings/model.rs:19`) gets a
  choice "Chat type for new Monos" with options Single and Threads, default Single, and the help
  line "Applies to Monos you create or clone from now on. A Mono's chat type cannot be changed
  later." Stored as the preference `monos.newChatType` (`single` or `threads`).
- **Mono page.** The Mono's settings, General section (`SettingsSection::General`,
  `MONOS/panels.rs:21`), shows a read-only row "Chat type: Single" or "Chat type: Threads" with the
  note "Set when the Mono was created. Clone the Mono to get a copy with the other chat type."
  The note's "Clone" opens the clone dialog (11.2).
- The Chief has no such row; it is always Single (V2).
- The "Reset conversation" setting (`MONOS/panels.rs:1773`) is shown for Single Monos only (5.4).

## 11. Clone Mono (V6)

### 11.1 What is copied

| Copied | How |
|---|---|
| Soul, memory (`SOUL.md`, `MEMORY.md`, `memory/*.md`) | Read from the source as **one job on the source's update queue** (section 8), so it is ordered after pending writes and no write lands halfway; written into the new Mono's folder under `FILES_LOCK` before the clone is added to the roster. |
| Habits (`habits.json`) | Same job. Every habit gets `enabled = false` (paused); `runs`, `running_since`, `run_requested`, `last_run_at`, `last_outcome` and `last_error` are cleared; `next_run_at` is recomputed when the user resumes it. |
| Heartbeat config | `heartbeat_minutes` copied, `heartbeat_paused = true`. `heartbeat.json` (run state) is not copied. |
| Browser settings | `Mono.browser` (enabled, Ardia profile and its name, allowed and blocked origins, level) and the Mono's `mono_browser_rules` row (lines, hash, confirmation). |
| Harness, model, effort, account | From the source's current chat settings (Single: its permanent thread's session; Threads: the source's own `Mono.chat_defaults`, 6.3), into `Mono.chat_defaults` of the clone. Access is copied for a Threads source only. |
| Projects, sessions it starts | `projects`, `subsessions`, `show_started_sessions_in_sidebar`, `use_sidebar_folders`. |
| Other Mono settings | `background`, `emoji`, `badge_emoji`, `accept_peer_messages`, `hidden`. |

| Not copied | Why |
|---|---|
| Sub-sessions (`launches`), documents and artifacts (`documents`, `desktop_*_ids`) | They belong to the original's work. |
| Transcripts and threads (`session_id`, `mono_threads` rows, `outbox`, reports, `seen_rows`, `peer_inbox`, `habit_sessions`) | The clone starts with an empty chat. |
| Chat type | The clone takes the current "Chat type for new Monos" (10.8). |
| Hotkey | Hotkeys are positional (the first 9 Monos in roster order, `MONOS/hotkeys.rs:20-26`); the clone is appended at the end of the roster, so no existing Mono's hotkey moves. |
| Browser secrets (`mono_secrets`), grants (`mono_browser_grants`), audit (`mono_browser_audit`) | Secrets stay with the Mono they were given to; grants are per conversation; the audit is history. |
| Mascot and color | The clone gets a fresh mascot and color as `Roster::create` picks them (`CORE/mono.rs:441-458`), so the two avatars can be told apart. |

- Workflows are global; those whose `reportTo` is the original stay unchanged (V6).
- The Chief cannot be cloned.

### 11.2 UI

- **Entry points:** "Clone Mono..." in the Mono options menu (the sidebar row's options button,
  `MONOS/mod.rs:2222`, and the Mono page's options, `MONOS/panels.rs:1869`) and the link in the
  chat type row (10.8).
- **Dialog** (the shared modal, `crates/monocode-gpui/src/modal.rs`): title "Clone <name>", a Name
  field prefilled "<name> (copy)" (trimmed to the 40-character limit of `Mono::normalize`, must not
  be empty), a line "Chat type: Single" or "Chat type: Threads" (from the setting, with a link to
  Settings > Monos), a short "Copied" and "Not copied" list, the note "Habits and the heartbeat
  start paused, so the two Monos do not run the same work twice.", buttons Cancel and Clone.
- **Result:** the clone is added at the end of the roster, saved, and opened on its General
  settings, like a new Mono (`Monos::create`, `MONOS/mod.rs:1915`). Its habits show "Paused" and
  its heartbeat setting shows a Resume control.
- **Failure:** if any file copy fails, nothing is added to the roster and the partly written folder
  is removed; the dialog shows "Could not clone <name>: <reason>".

## 12. Test plan

All tests run on Linux CI (`native.yml`) and in `native-macos.yml`. No sleeps, timers or wall-clock
assertions: time is injected (`now_ms` parameters), async order is driven by channels and GPUI
`TestAppContext::run_until_parked`, keystrokes use `secondary-...`.

**Both chat types (V3).** The dispatch, routing, unread, status, browser-lock, update-queue and
gone-session tests of 12.1 and 12.2 are written once over a helper that builds a Mono of a given
type, and run for `Single` and `Threads` (a loop over both types, or one test per type calling the
shared body). For Single the expected target is always the permanent thread; for Threads it is the
section 7 target.

### 12.1 Core unit tests (`monocode-core`)

- `mono_threads` schema: created on a fresh native store and on the shared mode's settings
  database; opening twice is a no-op; FTS triggers keep `mono_threads_fts` in sync on insert,
  update and delete.
- Queries: keyset page by `(last_activity_at, id)` returns 100 rows, no duplicates or gaps across
  pages with equal timestamps; counts by status and unread match a brute-force count; `EXPLAIN
  QUERY PLAN` of the page, count and session lookups uses the indexes (no full scan).
- Startup: `running` rows become `done`.
- Chat type: a saved Mono without `chat_type` reads as Single; `Roster::create` takes the
  "Chat type for new Monos" value; no public API changes the type of an existing Mono; the desktop
  preference reconcile keeps it.
- Migration: an existing Single Mono gets exactly one `single` row with its `session_id` and
  `seen_rows`; running it twice changes nothing; a Mono without a session gets a row with no
  session, filled in when `ensure_chat` creates the session.
- Clone (core): every "Copied" field of 11.1 equals the source's, every "Not copied" field is
  default; habits are disabled with cleared run state; `heartbeat_paused` is true; the browser
  rules row is copied and secrets, grants and audit are not; a soul write queued on the source
  before the clone is in the copy, one queued after is not (driven by the queue, not by time); a
  failed copy leaves no roster entry and no folder.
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

### 12.2 Monos tests (`zptah-monos`, GPUI, fake provider)

- Main composer message creates a thread and dispatches into its session only.
- Two threads of one Mono run turns at the same time; an internal message for thread A waits only
  for A.
- Routing table (section 7), one test per row: completion, needs input, choice card, browser card,
  habit report, heartbeat with and without content, workflow summary to `reportTo` and caller,
  peer message and peer reply, a launch saved before the upgrade → the permanent thread.
- Report thread: no session until the first reply; the seed row precedes the user message.
- Unread: per-thread `seen_rows`; dock count = unread threads; report never opened counts.
- Mono deletion deletes every thread session and its `mono_threads` rows (both types).
- Reset: a Single Mono's reset points the permanent thread at the new session and clears its
  unread state; a Threads Mono has no reset entry and `mono.reset` answers the error and changes
  nothing.
- Phone: a Single Mono's phone send lands in the permanent thread; a Threads Mono's phone send is
  refused with the "Open this Mono on the desktop" answer.
- Only threads with a running turn hold a harness process; an idle thread's view can be unloaded
  and is reloaded on reply.
- `app_caller` and `is_mono_session` recognize thread sessions.

### 12.3 View tests (GPUI, Linux)

- A Single Mono renders today's chat surface (no channel, no filter bar); a Threads Mono renders
  the channel.
- Settings > Monos chat type choice; the read-only "Chat type" row; "Reset conversation" only for
  Single.
- Clone dialog: name prefilled "<name> (copy)", empty name disables Clone, the clone appears at the
  end of the roster with the setting's chat type and paused habits.
- Filter chips, From and search combine; counts on the chips.
- Virtualized channel: with 10 000 threads only the visible rows are built; scrolling up loads the
  next page (driven by the test, not by time).
- Clicking a post opens `Route::Thread`; "Back to thread" from `Route::Session`; `Esc` closes.
- `secondary-shift-]` / `[` walk the filtered list.
- Floating panel: channel → thread → `Esc` → channel → `Esc` closes; remembers the thread across
  toggles; dock click opens the needs-input thread.
- Placeholder when the same thread is shown in two windows.

### 12.4 Manual checklist (macOS)

- Ardia spike (9.1) and two threads using the browser at once.
- Upgrade on a copy of a real data dir: every Mono is Single and unchanged; the phone still
  works for them.
- Clone a real Single Mono into a Threads Mono; its habits are paused; resume one.
- Reply to a thread older than the provider's cleanup period (6.2).

## 13. PR breakdown

There is no feature flag (V4): every Mono is Single until the user picks Threads in Settings >
Monos, and that choice is added only in PR 5, when the Threads surface is complete. PRs 1 to 4
move Single Monos onto the shared thread model with no visible change, plus Threads code that no
user can reach yet. Each PR follows "Developing the native app" (one test pass per task,
`cargo fmt`, `cargo nclippy`, related tests only).

| PR | Scope | Depends on |
|---|---|---|
| 0 | **Clone Mono** (section 11): the `chat_type` field (always Single until PR 5), `heartbeat_paused`, `chat_defaults`, the copy under the existing `FILES_LOCK` and hash check (switched to the update queue in PR 1), the dialog and menu items. Tests: the clone parts of 12.1 and 12.3. Independent of threads; can land first. | - |
| 1 | Ardia spike (9.1, result in the PR). Core: `mono_threads` table, indexes and FTS with its schema migration, the `single` row migration (5.3), paging and count queries (14.2, 14.3), struct changes of 5.2, update queue (section 8, and the clone switched to it), browser gate per route, per-session cards, `page` per route, `TAB_OPEN` (9.2). Tests 12.1 for both types. | - |
| 2 | One code path: `resolve_target`, per-thread dispatch (section 6 without Compact), `chats` keyed by session and loaded on demand, Single Monos running on their permanent thread with today's UI, per-thread unread and status driving the sidebar and dock, browser UI per thread (9.3), reset scoped to Single (5.4). Tests 12.2 dispatch, unread and reset for both types. | 1 |
| 3 | Async routing (section 7) through `resolve_target`: launches, needs input, cards, peers, reports and workflow summaries (root threads for Threads, the permanent thread for Single), the phone refusal for Threads Monos. Tests 12.2 routing for both types. | 2 |
| 4 | Threads surface: virtualized and paged channel, filter bar, thread page `Route::Thread`, extracted composer, floating panel channel and thread, thread search and global search, `secondary-shift-]/[`. Tests 12.3. | 3 |
| 5 | Compact thread (6.1), gone provider sessions (6.2, both types), Mono rule line (8.4), the "Chat type for new Monos" setting and the read-only type row (10.8), which makes Threads reachable. Polish. | 4 |

## 14. Scale (U5)

Target: one Mono with up to a million threads stays fast to open, scroll, filter and search, and
costs nothing for threads that are idle.

### 14.1 Virtualized channel

The channel (and the floating panel's channel) renders only the rows in the viewport plus a small
overscan, with GPUI's `uniform_list` or `list` state and measured heights cached per thread id.
Off-screen rows are not built. The loaded pages are the only data in memory.

### 14.2 Keyset pagination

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

### 14.3 Counts

Running, Needs input, Unread and Failed counts are never computed by scanning threads in memory.
They come from `SELECT status, COUNT(*) FROM mono_threads WHERE mono_id = ? GROUP BY status` and
`SELECT COUNT(*) ... WHERE mono_id = ? AND unread = 1`, both index-only. The results are cached
per Mono as `ThreadCounts` and adjusted in memory on every status or unread change, so the
queries run only on open and after a migration. The sidebar, chips and Agent Dock read the cache.

### 14.4 Search (FTS5)

- Root posts: `mono_threads_fts` (5.1), trigram tokenizer, case-insensitive.
- Replies: the existing disposable search cache (`CORE/search/index.rs`, a separate
  `<db>.search.sqlite3` with `rows_fts`, FTS5 trigram, `:146-175`) gains the thread's `mono_id`
  and `thread_id` on its `docs` rows, so a thread search is one FTS query filtered by Mono. The
  indexer must include thread sessions (they are hidden sessions; verify in PR 4 that the indexer
  does not skip them). Its version stamp is bumped, so the cache rebuilds once.
- The two result sets are merged by thread id, ranked by `bm25` then `last_activity_at`, and paged
  like the channel.

### 14.5 Session lookups

- `session_id → thread` uses the unique partial index `mono_threads_session`.
- The sidebar and session lists hide thread sessions with one `NOT EXISTS (SELECT 1 FROM
  mono_threads WHERE session_id = ...)` filter (or an equivalent set lookup per page), not a list
  held in memory.

### 14.6 Processes and memory

- Only a thread with a running turn holds a harness process. An idle thread holds no process, no
  CPU and no transcript in memory beyond what an open view shows; its next reply resumes the
  provider session (`--resume`), or starts a fresh one as in 6.2.
- A thread's `Conversation` entity exists only while the thread is open in a view, running, or
  waiting for input. Others are dropped and rebuilt from the store on demand.

## 15. Phone and web (V4)

- **Single Monos:** unchanged. `Mono.session_id`, `Mono.seen_rows`, `chat_for`, `mobile_send`,
  `mono.reset` and every reader listed in 3.1 keep their meaning, because the permanent thread is
  that same session.
- **Threads Monos:** out of scope for this spec. The phone catalog still lists the Mono (its
  status and unread count come from its rows), but `session_id` is None, so there is no
  transcript; a phone send is refused with "Open this Mono on the desktop" and `mono.reset`
  answers the error of 5.4. A later phone spec adds threads to the Host protocol.

## 16. Risks

- **Ardia parallelism** is read from code only; the spike decides (T10).
- **Cost:** with no thread limit (T3), many parallel threads mean parallel provider usage; usage
  limits surface per thread as today's notice.
- **Direct file edits** by the harness bypass the queue (8.4).
- **One-viewport rule:** more `Conversation` entities, more placeholder cases; covered by 12.3.
- **Phone (V4):** Threads Monos cannot be used from the phone until the phone spec lands.
- **One code path (V3):** moving Single Monos onto the thread model touches every existing Mono.
  PRs 1 to 4 keep their surface unchanged and the tests run for both types, but a regression would
  hit all users, not only Threads users.
- **Many hidden sessions:** each thread is a session row. Thread sessions are **not** added to
  `Roster.hidden_sessions` (a JSON list saved whole; it cannot hold a million ids); sidebar and
  session lists hide them through the `mono_threads.session_id` index (14.5).
- **Gone provider sessions:** a summary from the app's transcript loses detail compared with the
  provider's own session (6.2).

## 17. Open items

None. The four points left open after #253 were resolved by U1 to U4 and revised by V1 to V6.
Phone and web (section 15) and the Chief (T11) are separate specs.

## 18. Future work

- **Retention and cleanup (U7).** Not in this spec. Measured on the owner's real database: a Mono
  exchange is about 15 to 25 KB, an average session transcript about 104 KB (max 6.4 MB). At 500
  threads a month that is about 50 to 125 MB a month of transcripts plus 30 to 50 percent for FTS,
  about 1 to 2 GB a year in total, which SQLite handles with the indexes and paging of section 14.
- A possible later step: trim tool output from the transcripts of old threads and keep the chat
  text, so old threads stay readable and continuable (6.2) at a fraction of the size.
