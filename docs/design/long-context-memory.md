# Long context and memory for Monos

Status: proposal, for discussion. Docs only; no code in this PR.

## Problem

- **Auto-compact moved.** Since Claude Code 2.1.334, auto-compact defaults to about 400K tokens on most 1M-context models (see `/autocompact`; the window is settable with `autoCompactWindow`, `CLAUDE_CODE_AUTO_COMPACT_WINDOW` or `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE`). From 2.1.336 the CLI's own status line computes its percentage against that window.
- **The meter is misleading.** zptah takes the window from `modelUsage[*].contextWindow` (1M), so the meter reads "35% · 351K / 1M" while the session is already near 88% of the point where the CLI compacts. Any "warn at 75%" rule computed against 1M never fires in time.
- **Compaction loses state.** Open work, user decisions and "waiting on" items live only in the conversation and are summarized away.
- **Mono memory is thin.** `memory.search` is keyword-only, the transcript's FTS5 index is not reachable by Monos, and there is no Mono-owned task state (Today is the user's list).

Guiding principles: local-first (no new cloud dependency; embeddings optional and on-device), the transcript (`blocks_json`) stays the source of truth and context is a view built from it, memory stays human-readable, injected blocks keep the hash-gated re-send so the prompt cache is protected.

## P0: threshold meter, compact controls, checkpoint

P0 code is in progress in a separate PR; it is summarized here for context.

- **Threshold meter.** `Usage` gains the effective compact point. The meter shows `351K / 400K before auto-compact · 1M max`, with the percentage computed against it and a tick on the bar. When the source is unknown the label says "(estimated)".
- **400K / 1M choice.** "Auto-compact at: 400K (recommended) · 1M · custom", per session and per Mono, with an app-wide default. Passed to the CLI through `CLAUDE_CODE_AUTO_COMPACT_WINDOW`; a change applies from the next turn. The CLI then compacts near 367K (the window less its ~33K buffer), but only while its auto-compact is on: `autoCompactEnabled: false` in the account's `.claude.json` (the CLI's `/config` toggle) or `DISABLE_AUTO_COMPACT` switches it off whatever the window says. A local launch therefore drops a `DISABLE_AUTO_COMPACT` or `DISABLE_COMPACT` inherited from the login shell (the session's own environment may still set them). As a backstop the app does what the *Compact now* button does when a Claude turn ends Ready at or above the threshold with nothing queued: a Mono other than the Chief goes through its manager, so the checkpoint turn runs first; other chats compact at once. It does nothing while a Compact now is in progress, and tries once per context size, so a failed compaction is not retried in a loop. Remote Claude sessions started by the Host do not get the environment cleanup (it lives in the local launch path); the backstop still covers them.
- **Compact now / New session with summary.** The meter becomes a button opening a popover. *Compact now* takes optional focus text and reuses the existing `/compact`. *New session with summary* reuses the existing handoff, but only for a normal session: a Mono's chat (the Chief too) does not offer it, on the desktop and the PWA, and the host refuses `sessions.handoff` for it, because the new session would be a plain one with no soul, memory or checkpoint. A Mono keeps *Compact now*, which writes the checkpoint first. Both are disabled with a tooltip when they cannot run (busy, unsupported provider).
- **CHECKPOINT.md.** Each Mono gets a small overwritten file (own 8 KiB cap, outside the `MEMORY.md` cap) with fixed sections: Open work, PRs / branches, User decisions (verbatim, dated), Waiting on, IDs / paths / state, Next step. A hidden turn updates it before a manual compact or handoff, and once when usage crosses `compact_at − max(40K, 10%)`. If compaction arrives unannounced, a mechanical fallback (the handoff brief) is appended under `## Auto (unverified)`. It is re-injected as a `<checkpoint>` section of `<monocode_context>` on the first turn after compaction.

## P1: board, recall, memory format

### Mono task board

- A separate per-Mono board, not an extension of Today. Today is the user's cross-source list with source ownership and reconcile semantics; the board holds work state the Mono tracks (for example "PR is waiting for CI").
- The user can see and edit it: mark done, delete, reprioritize, add notes for the Mono. Items waiting for the user's decision are pinned to the top. It appears as a tab next to Today and is aggregated in the dashboard (P3).
- Model: `mono_tasks` with states `todo | doing | waiting | done | dropped`, `waiting_on`, `check_at`, links, and an optional link to a Today item. Preferably event-sourced (immutable task, an events table, a rebuildable state cache with a "cache equals rebuild" test), which also feeds approval and time statistics later.
- A capped `<board>` block (about 1.5 KB: doing, waiting with `check_at`, top todo) is part of the Mono context and changes only when the board changes. Tools: `board.list`, `board.add`, `board.update`, `board.done`. The default heartbeat habit checks waiting items whose `check_at` has passed.
- **Implemented.** `monocode-core/src/mono/board.rs` (model, fold, `<board>` block, `board.*` actions and the user's changes) and `store/mono_board.rs` (tables `mono_tasks`, write once; `mono_task_events`, append only; `mono_task_state`, the rebuildable cache, written in the same transaction as the event). Items carry `priority` (high, normal, low) for reprioritizing; `waitingOn: "user"` marks "waiting for your decision" and pins the item to the top. Only the user deletes an item (an event; the item leaves every list). A habit run or heartbeat may add, update and close items but not drop them. At most 200 open items per Mono. Desktop: the "Mono tasks" tab next to Overview (which holds Today) in the Mono panel. PWA: "Mono tasks" on the Mono's profile, through `mono.board` (read) and `mono.boardUpdate` (control). The `today_key` link is `todayId`, stored only; closing a Today item does not yet close the linked board item.

### `recall.search` over the existing FTS5 index

- Extend the existing search sidecar (already rebuilt from `blocks_json` by fingerprint) with per-turn chunks and an FTS5 table. Tool results are stored as first/last lines plus path or URL; the full text stays in the transcript.
- Tools: `recall.search {query, since?, project?, kinds?, limit}` and `recall.open {session_id, anchor, lines}`. A Mono sees its own chat, its habit runs and sessions in its projects; the Chief sees everything.
- Query behavior: try AND, fall back to ranked OR when results are sparse, support prefix terms, add trigram for identifiers. When nothing matches, return a map of projects/Monos/kinds that have data so the agent can retry. Cap output size.
- Idle-time session digests (5-10 lines: goal, outcome, PRs, decisions) give a hierarchy of digest, chunk, raw block.
- Privacy: secrets redacted on index (existing regex set plus an entropy check), recall on/off, retention (forever / 90 / 30 days), per-project exclude, "forget this session", incognito sessions never indexed. The index is a cache; deleting it loses nothing. `memory.search` moves to FTS at the same time.
- **Implemented (first step).** `recall.search {query, since?, project?, limit?}` runs on the existing trigram cache as it is (no new chunk table yet): `search/recall.rs` parses the query (terms of 3+ characters, quoted phrases, a trailing `*` accepted; trigram terms already match inside words, so `deploy` finds `deployment`), `store/shared/recall.rs` brings the Mono's sessions up to date by fingerprint, as the user's search does, and asks FTS5 for rows with every term, adding rows with any term ranked by bm25 when that finds fewer than 3. Hits carry the session id, title, local date, project, role, row anchor and a snippet with secrets masked, at most 3 per session and 20 in all. With no hit the answer suggests the query's terms that match alone, frequent words of session titles and the projects with sessions. Scope: the Mono's chat, its habit runs and launched sessions, and the non-hidden sessions of its projects (another Mono's chat or habit run is hidden), archived ones included; the user's search now keeps archived sessions' cached rows instead of dropping them. Snippets are masked on the whole message before the window is cut. `sessions.read` accepts only sessions whose folder is exactly the current project, so the notice says which hits can be read further. Not yet: cloud sessions of a project (`sessions.list` reaches them through cloud targets, `recall.search` scopes by local folder only), `recall.open`, `kinds`, digests, the privacy settings and the Chief.

### Memory fact format and the three stores

Each durable fact is one entry, ideally "fact, why, how to apply" with an optional `type` (gotcha / decision / convention) and `source`. Each carries a **confidence mark** (`✔` confirmed by the user, `?` unverified, the default for Mono-written facts, `⚠` disputed) and a **use count** (how often it was actually recalled). Recall orders by confidence, then recency. Stale or superseded facts are proposed for cleanup by the Mono, never auto-deleted; the use count informs what to archive.

- **Implemented.** `monocode-core/src/mono/memory/facts.rs` reads and writes `- DAY · MARK fact · why … · how … · type … · source … · until DAY`, where MARK is `✔`, `?` or `⚠`. Older lines (`- DAY · fact[ · until DAY]`) and free text read as unmarked facts and are never rewritten unless someone edits them. A Mono writes `?` (or `⚠` with `confidence: "disputed"`) through `memory.add`/`memory.replace {fact, why?, how?, type?, source?, confidence?}` and cannot write `✔`; a fact the user types or edits in the Memory page is `✔`, and the user confirms a Mono's fact with one click. `memory.search` orders hits by confidence, then date, and counts each returned fact as one use in `memory-uses.json` (keyed by the fact text, kept out of MEMORY.md so a use never changes the context or the editor's hash). `memory.review` and the Memory page's "Suggested cleanup" list superseded, expired, disputed and unconfirmed facts not recalled for 90 days; the user archives what they agree with. Counting starts when the Memory page or `memory.review` first looks (a `since` entry in `memory-uses.json`), and the 90 days run from the later of a fact's date and that day, so a memory that existed before counting is not called unused for time nobody measured. `memory.remove` now moves the line to `memory/archive.md` instead of deleting it (a line from a topic note ends with `from topic NAME`), and `memory.add` answers `duplicate: true` when the fact is already there and nothing was written. A legacy line whose text starts with `? `, `✔ ` or `⚠ ` or contains ` · why `, ` · how `, ` · source ` reads as a mark or fields; the file is untouched until someone confirms or edits that line, which then writes it in the new layout. Not yet: memory search on FTS, the end-of-day review habit and cards for proposals.

| Store | Holds | Lifetime | Cleaned by |
|---|---|---|---|
| Memory | Facts and decisions | Permanent, survives sessions and compaction | Mono proposes, user approves |
| Task board | Work state in progress | Until done | Closed when done; never written to memory |
| CHECKPOINT.md | State needed to survive compaction | Temporary, overwritten | Overwritten on next checkpoint |

Some of these ideas (event-sourced entries, confidence marks, recall output design, a checkpoint review prompt that shows candidates and writes only approved ones) are borrowed from a prior internal MCP project.

## P2: autonomy, playbooks, actions, audit

Autonomy levels and the audit trail were implemented; the levels, per-class levels and task categories were then
removed (#316) and every Mono acts. Only two hard rules remain, both enforced by the browser (payments ask;
passwords and one-time codes are typed only from the zptah Vault), with the audit trail kept; saved passwords and codes
live in the shared zptah Vault, which Monos use without seeing values. See
[`docs/native/mono-autonomy.md`](../native/mono-autonomy.md). The design notes below on levels are history.
Playbooks and the nightly check are implemented; see [`docs/native/mono-playbook.md`](../native/mono-playbook.md). One
playbook per Mono (the process it owns) rather than one per habit, and the nightly check also reviews PRs, sessions and
token use, and the gate lets only its reads through.
Mono actions are implemented as user-defined one-click buttons (name, prompt template); see
[`docs/native/mono-actions.md`](../native/mono-actions.md). Typed, schema-validated commands with card output remain a
later step.
The trail is its own table (`mono_actions_log`): a row is never updated, rows older than 180 days or beyond the newest 5000 per Mono are deleted as the Mono writes, and a deleted Mono's rows go with it. Text is masked by pattern only, so what is typed into a terminal is never copied (only its length). Approvals reuse the browser approval queue rather than a
separate `approvals` table.

- **Autonomy levels.** Observe (read and report only), Propose (prepare the change and ask; act on approval, using the existing propose card that the model cannot confirm itself), Act (do it and report). Set per Mono and per task category (for example review fixes = Act, VPS upgrade = Propose); existing `BrowserLevel` maps into the browser category. Enforcement sits at the single `app_call` choke point, with each action declaring a category (an undeclared action fails CI and defaults to Propose).
- **Hard rules always on at every level.** Never merge, payments always ask, never type passwords or OTP, no force-push, no data deletion, no widening access. This turns rules that live as prose in the soul into visible settings.
- **Promotion suggestions.** From approval history (for example 20+ proposals in 30 days, 95%+ approved unedited, no recent rejection) the UI may suggest "let this Mono act on X". Never automatic. This needs its own security review.
- **Playbooks.** A read-only markdown file per habit or job (steps, definition of done, sources, escalation). The Mono reads it but cannot write it; the user edits it. Injected next to the habit instructions.
- **Nightly check.** A cheap daily habit compares recent runs with their playbooks and reports skipped steps, unexpected actions, repeated failures, unmet definition of done, dead references, or a stale board. It posts one card or `NOTHING_TO_REPORT` and proposes playbook edits as diffs.
- **Mono actions.** Typed, schema-validated commands (for example `open_pr_review`, `triage_ci_failure`, `site_read`) invoked via `actions.run`, checked against autonomy, returning structured output rendered as a card, instead of free-text prompts with prose parsed back.
- **Audit trail.** Every action logs what was done, why, based on what, who approved and when (`mono_actions_log`, built on an `approvals` table), with a viewer. Most important at Act.

## P3: later

- **Local embeddings.** Optional, off by default: sqlite-vec (pinned, pre-v1) plus a small on-device model, downloaded on opt-in, fused with BM25 by reciprocal rank fusion, kept in the rebuildable sidecar.
- **Monos dashboard.** Cross-Mono page: role, autonomy summary, board counts, habit health, pending and approved proposals, weekly tokens and cost, context pressure. "Time saved" is an estimate (baseline minutes per action class), shown after raw counts and labeled as such. The PWA gets a read-only version.

## Mapping from the "Grok Bot accounting" article

| Idea in the article | zptah mapping |
|---|---|
| Each bot owns a whole process | Mono playbook |
| Humans only for judgment and approval | Autonomy levels plus "waiting for your decision" on the board |
| Periodic reconciliation | Nightly check |
| Standardized repeated actions | Mono actions |
| Overview of many bots | Monos dashboard (P3) |

## Suggested PR order

1. Threshold meter plus Compact now / New session with summary (desktop) and the 400K / 1M choice
2. CHECKPOINT.md, its tools and re-injection (including memory confidence marks and use counts)
3. Checkpoint before compact and near the limit
4. PWA: context usage, compact and handoff
5. Task board (data, tools, context block), then its UI and cards
6. Recall index, then `recall.search` / `recall.open`, then digests
7. Autonomy levels (own security review), promotion suggestions, audit trail
8. Playbooks and nightly check; Mono actions
9. Dashboard; optional embeddings

## Risks

- The checkpoint turn costs tokens and latency, and lands just before a compaction that rebuilds the cache anyway; keep it short and allow skipping it.
- Providers differ: Codex token counts and auto-compact settings differ from Claude's and need per-provider thresholds. Provider defaults may change again, so the zptah-owned setting is explicit and always passed through.
- Redaction can miss secrets in the recall index; mitigated by entropy checks, per-project exclude, retention and keeping the index on-device.
- FTS on Vietnamese: diacritic-folding conflates some words and trigram over-matches; index both and evaluate on real transcripts.
- Board sprawl and staleness: cap the context block and flag stale items.
- Autonomy is security-critical: unclassified actions default to Propose and the hard rules are not overridable.

## Open questions for the maintainer

1. **Checkpoint scope:** Mono chats only, or also plain coding sessions (stored per session)?
2. **After "New session with summary":** archive the old session automatically, or keep both?
3. **Auto-checkpoint threshold:** is `compact_at − max(40K, 10%)` right? Should the app ever auto-compact itself, or only checkpoint and leave compaction to the provider?
4. **Board and Today:** may Monos promote a board task into Today (user-visible), or only link to one?
5. **Recall default:** on for all projects with 90-day retention, or opt-in?
6. **Autonomy categories:** is the list right (sessions, PRs, Today, outside messages, browser, workflows), and who may change levels: only desktop, or the PWA too?
7. **Time-saved baselines:** fixed defaults, or ask the user per action category?
8. **External knowledge:** should a Mono be able to use an external MCP knowledge source for recall, kept separate from local recall?
