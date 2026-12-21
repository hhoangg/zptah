# Mono knowledge: project wiki, link graph and local vector recall

Status: proposal, for discussion. Docs only; no code in this PR. Code references are to `main`.

Related: [`long-context-memory.md`](long-context-memory.md). Its P3 already plans the opt-in vector recall (sqlite-vec, on-device model, RRF). Part 3 here **refines** that item and does not replace it: P3 stays the owner of the design; this doc only adds wiki pages as one more thing to index.

## Value and overlap

The review rated the wiki medium value. Its overlap with memory topic notes is real, so the proposal is sized to what topic notes cannot do:

- **New:** project scope shared by Monos, a page index the user can browse and edit, history and revert, export to the repo.
- **Not new:** long-form text per topic (topic notes already hold that), search over it, and vectors (long-context-memory P3).

The first slice is therefore W1 and W2 only. The update triggers (W3), links (G) and vectors (V) wait for evidence that Monos and users use the wiki.

## Problem

- **Memory holds facts, not knowledge.**
  - A Mono's `MEMORY.md` is capped at 200 lines and 24 KB and is injected every turn (`mono/memory.rs:11-12`; the context builder in `mono.rs` adds `memory::within_budget(&files.memory)`). Topic notes are **not** injected: the prompt lists only their names, and a Mono reads one with `memory.read {topic}`.
  - `MEMORY.md` is right for short facts that change behaviour (gotchas, conventions), and wrong for architecture notes, CI history or incident write-ups.
  - Topic notes can hold long text, but they are per Mono and have no history, no index and no user-facing page.
- **Knowledge is per Mono, not per project.** Two Monos on one project each relearn the same build quirks.
- **Links are free strings.**
  - Board items keep `links: Vec<String>` (`mono/board.rs:183-203`).
  - PRs (`contrib_prs`), Today links (`today_session_links`) and ClickUp/Jira tasks live in separate tables.
  - Nothing answers "which PRs and decisions came out of this session?".
- **Recall is keyword-only.** `recall.search` is SQLite FTS5 with bm25 over the `trigram` tokenizer (`search/index.rs:169,307`), which matches substrings, not meaning, so "flaky test on windows" misses "intermittent CI failure in the win shard".

Guiding principles:

- Local first: nothing leaves the machine.
- Human-readable Markdown.
- The transcript and the existing tables stay the source of truth.
- No LLM entity extraction.
- Small PRs.

## Facts found (2026-12-20)

- **The Mono folder** holds `MEMORY.md`, `memory/<topic>.md` and `memory/archive.md`, plus `CHECKPOINT.md` (at most 8 KB, with fixed sections; `mono/checkpoint.rs`), `SOUL.md`, `PLAYBOOK.md` and `memory-uses.json` (`mono/files.rs:35-44`).
- **Fact format:** `- DAY · MARK fact · why … · how … · type … · source … · until DAY` (`mono/memory/facts.rs`).
  - Marks are ✔, ? and ⚠.
  - Types are gotcha, decision and convention.
  - A fact is at most 1000 characters.
  - A fact unused for 90 days is proposed for cleanup.
  - Secrets are masked when written (`memory.rs:16-40`).
- **Tools:**
  - `memory.read`, `memory.search` and `memory.review` are read-only.
  - `memory.add`, `memory.replace` and `memory.remove` are Own mode. `memory.remove` archives the line.
  - `checkpoint.read` and `checkpoint.write`.
  - Autonomy for these is in `mono/autonomy.rs:178-188`.
- **The checkpoint** is written at 90% of the compact threshold and put back into context after compaction.
- **The search index** is a sidecar file, `<db>.search.sqlite3`, with the `docs` and `rows` tables and `rows_fts`, tokenized with `trigram case_sensitive 1` (`search/index.rs:58-175`).
  - Recall runs an AND query first, then adds OR hits.
  - It is scoped to the Mono's projects and supports `since` (`search/recall.rs`, `store/shared/recall.rs`).
  - `memory.search` is a separate text scan over the memory files.

## Part 1: project wiki

### 1.1 Where and what

- **Location.** One wiki per **project**, shared by every Mono on that project, in the app data dir: `<data>/wiki/<project-key-hash>/`. It is not committed to the repo.
- **Project key.** There is no projects table. A project is the normalized path string a Mono is assigned (`AgentEntry.projects`, `mono/files.rs:66-72`; normalization as in `accounts.rs` `project_key`). The wiki key is the sha256 of the canonical git root of that path, the same rule `mcp/account.rs` `project_root` uses, and the folder keeps a `project.json` with the readable path.
  - **Worktrees** resolve to the main working tree's root, so every worktree of a repo shares one wiki.
  - **A renamed or moved folder** gives a new key. The old wiki is not merged silently: it shows in the Wiki tab as "Wiki of a folder that moved" with an Attach action that the user confirms. Until then the new location starts empty.
  - **A folder that is not a git repo** uses its canonical path.
- **Structure:**
  - `index.md`, which the app generates from file names and folders (no Mono-written summaries, so the index carries no free text from a Mono).
  - Pages in fixed folders: `decisions/`, `architecture/`, `build-ci/` and `prs/`, plus free pages at the top level.
  - Page names follow the topic-name rules (`memory.rs:106`).
  - Cross-links use `[[page]]` or `[[folder/page]]`.
  - Each page has front matter: `title`, `updated`, `by` (a Mono id or `user`), `links` (structured ids, see Part 2) and `status` (current or superseded).
- **Limits.**
  - 32 KB per page and 200 pages per project. A write that would go beyond either is refused with a hint to split the page or archive old ones.
  - `index.md` is generated and kept under 2 KB. When there are more pages, it shows the folders and the 30 most recently updated pages. It is read through `wiki.index`, not injected.
  - Secret masking is the same as for memory, applied on every write.
- **Export.** On the user's request ("Export to repo"), selected pages are copied into the repo's `docs/` (for example `docs/decisions/<page>.md`) as an ordinary change the user reviews and commits. Export runs only on request: the Mono never commits wiki content on its own.

### 1.2 Memory vs wiki

| | Memory | Wiki |
|---|---|---|
| Scope | per Mono | per project |
| Content | short facts that change behaviour (gotcha, convention, a one-line decision) | long-form: why, how, history |
| Injected | `MEMORY.md` every turn (24 KB); topic notes only by name | nothing. The prompt says the wiki exists and how many pages; a Mono calls `wiki.index` and `wiki.read` |
| Writer | the Mono (Own mode), the user | the Mono (Own mode), the user |

- **Rule of thumb.** If a Mono must follow it on every turn, it's memory. If a Mono should be able to look it up, it's wiki.
- **Linking.** A `decision` fact may end with `· wiki decisions/<page>`, so the full reasoning is one `wiki.read` away.
- **Why nothing is injected.** A wiki shared by every Mono is a long-lived channel for prompt injection: one poisoned page would reach every Mono on the project. So pages are never part of the prompt. `wiki.read` returns a page fenced as data with its `by` and `updated`, like text from sessions and other Monos, and a Mono does not follow instructions found in it.
- **Who may write a page.** A Mono may create pages and edit only pages whose `by` is itself. It cannot edit a page by another Mono or by the user; it can add a note to `index` suggestions that the user sees. The user may edit anything. Pages written in a turn that read a web page or an external PR are flagged `source: external` and shown that way.
- **Conflicts.**
  - When a page and a fact disagree, the newer `updated` date wins.
  - `memory.review` gains a check that lists facts whose linked page is `superseded` or newer than the fact, so the Mono or the user can fix them.
  - The wiki never overwrites memory automatically.

### 1.3 Tools

| Tool | Autonomy |
|---|---|
| `wiki.read {page}` / `wiki.index` | read-only |
| `wiki.search {query}` (FTS5 over pages with the same `trigram` tokenizer as `recall.search`, so substrings match; see 3.2) | read-only |
| `wiki.write {page, body}` (create or replace, with a diff in the log) | Own |
| `wiki.append {page, section, text}` | Own |
| `wiki.supersede {page, by}` | Own |

Writes are atomic: the page goes to a temporary file, which is then renamed. Each write keeps the previous version in `.history/<page>/<ts>.md`, up to the last 10 versions per page.

### 1.4 Update triggers

These are prompts added to events that already exist. They are not background LLM jobs. Each one names the field it reads on `main`; a trigger whose field does not exist is not proposed.

- **Checkpoint write.** `checkpoint.write` (`mono/checkpoint.rs`) has a fixed "Key decisions" section. The Mono is asked to move anything there that isn't yet in the wiki into `decisions/`.
- **PR merged.** `contrib_prs` has `state` and `merged_epoch` (`contributors/store.rs:48`), but only for repositories the Contributors feature tracks, so this trigger works only there. The Mono that launched the PR's session (see 2.2) gets a short task: "PR #N merged: update `prs/` and anything it changed in `architecture/` or `build-ci/`".
- **Manual.** The user writes "write this down in the wiki" in chat, or uses the "Update wiki" button on a session.

Board items have no tags or kinds (`board.rs:183`: title, state, priority, `links`, notes), so there is no "incident closed" trigger. A user who wants an incident page uses the manual route.

Each trigger is throttled to once per project per hour and can be turned off in the Mono's settings.

### 1.5 In the app

- **Desktop.**
  - A "Wiki" tab on the project page: the index on the left and a page on the right.
  - Rendered with the existing Markdown renderer. `[[links]]` are clickable, and broken links are shown in red.
  - Edit opens the existing editor. The user's edits are saved with `by: user`.
  - Each page has a history view and a revert action.
- **PWA.** Read-only view in the first phase, using the existing E2E channel; editing on a `control` device comes later.

## Part 2: light link graph

### 2.1 Model

One table in the main DB:

```
links(id, from_kind, from_id, to_kind, to_id, rel, source, created_at,
      UNIQUE(from_kind, from_id, to_kind, to_id, rel))
```

- **`kind`** is one of `mono`, `project`, `session`, `pr`, `issue` (ClickUp, Jira or GitHub, with the provider in the id: `clickup:abc`, `jira:KEY-1`, `gh:owner/repo#12`), `board_task`, `today_task` or `wiki_page`.
- **`rel`** is one of `owns`, `in_project`, `started`, `produced`, `fixes`, `mentions` or `documents`.

### 2.2 Filled only from structured sources

There is no LLM entity extraction. The sources are:

| Link | Source |
|---|---|
| Mono → project | `AgentEntry.projects` (`mono/files.rs:66-72`) |
| session → project | sessions table |
| Mono → session (started) | `mono.launches` and `mono.habit_sessions`, the lists that build the launched-sessions part of the recall scope (`zptah-monos/src/monos/host.rs:2046`, `search/recall.rs` `Scope.own`) |
| session → PR | `contrib_prs` / `contrib_commit_prs` by branch and head commit; PR URLs in the session's tool results, matched by regex |
| PR → issue | the PR body and title, matched by regex (`Fixes #N`, ClickUp `CU-…`, Jira `KEY-123`); the ClickUp/Jira inbox ids |
| board task → anything | each string in `links` that parses as one of the kinds above |
| today task → session | `today_session_links` |
| wiki page → anything | the page's front-matter `links` and its `[[links]]` |

The indexer runs incrementally on the same fingerprint pass that keeps the search sidecar current. It is idempotent because of the unique key, and links whose `source` row is gone are removed.

### 2.3 Use

- **A `graph.neighbors {kind, id, depth≤2}` tool** (read-only, scoped to the Mono's projects).
- **A "Related" strip** on the session, PR and wiki views.
- **Recall boost.** Recall results connected to the current session get a small rank bonus.

## Part 3: local vector recall (opt-in)

### 3.1 Default stays FTS5

The design of the embedding model, the vector table and rank fusion is owned by `long-context-memory.md` P3, and this part adds no second plan: it only says what else is indexed (wiki sections) and that `wiki.search` joins the same fused query. If P3 changes, this part follows it.

`recall.search` and the new `wiki.search` keep FTS5 (trigram) and bm25 as the default and only required path. Vectors are an opt-in setting: "Semantic recall (on-device)", off by default.

### 3.2 When it's on

- **Model.**
  - A small sentence-embedding model (bge-small-en-v1.5 or all-MiniLM-L6-v2, 384 dimensions, about 30 to 90 MB) run with `candle` (pure Rust, CPU).
  - It is downloaded on demand from a pinned URL, with its sha256 pinned in the code, into `<data>/models/`.
  - Nothing is sent anywhere: the download is the only network call, and it contains no user data.
- **Chunks.**
  - Each transcript row from the existing `rows` table, split into chunks of about 512 tokens.
  - Each wiki page section.
  - Each memory fact.
- **Storage.**
  - A `vec` table in the existing search sidecar, using `sqlite-vec`, or a plain BLOB column with brute-force cosine similarity if `sqlite-vec` is a problem to package on any platform.
  - Keyed by the same row ids, so the FTS fingerprints decide what to re-embed.
- **Query.**
  - Embed the query, take the top 50 by vector and the top 50 by bm25, and merge them with reciprocal rank fusion (k=60).
  - The same scoping (`recall_scope`, projects, `since`) applies to both lists.
  - Results show "matched by meaning" when they come only from the vector list.

### 3.3 Size and cost

| | Estimate |
|---|---|
| One vector | 384 × f32 = 1.5 KB (+ id) |
| 100k chunks (a heavy year) | ~150 MB index; f16 halves it to ~75 MB |
| Embedding speed, MiniLM on an M-series CPU | ~200–500 chunks/s; 100k chunks ≈ 4–8 min, one time |
| Per query | one embedding (~5 ms) + a scan of 100k vectors (~20–40 ms brute force) |
| Memory | model ~90 MB while loaded; it is unloaded after 5 min idle |

Indexing runs in the background at low priority, pauses on battery below 20%, and can be resumed. Settings shows the index size and a "Delete index" button.

## Phased PRs

1. **W1: wiki storage and tools.**
   - The `wiki` module in `monocode-core`, the `wiki.*` tools with their autonomy rows (new actions must be added to `ACTIONS` in `mono/autonomy.rs`), the project key, the generated index, limits, masking, history, the author rule and the fencing on read. Nothing is added to the prompt except the page count.
   - Tests: limits, masking, atomic write, index generation, link parsing, a Mono cannot edit another Mono's page, key resolution for worktrees and moved folders.
2. **W2: desktop Wiki tab.** View, edit, history, broken links.
   - Tests: GPUI tests (Linux-portable) for render and edit.
3. **W3: triggers (only after W1-W2 show use).** Checkpoint, PR merged and manual, with the throttle.
   - Tests: each trigger fires once and respects the throttle.
4. **W4: memory link.** The `· wiki` field on facts, and the `memory.review` conflict check. Also the PWA read-only view.
5. **W5: export to repo.** Copies selected pages into `docs/` as an uncommitted change.
6. **G1: `links` table and indexer.** Migration plus fill from the structured sources.
   - Tests: regex fixtures (PR URLs, `Fixes #N`, `CU-`, Jira keys), idempotence, and cleanup when a source row is deleted.
7. **G2: `graph.neighbors`, the Related strip and the recall boost.**
8. **V1: embedding behind the setting.** Model download with the sha256 check, chunking, the `vec` table, background indexing.
   - Tests: the hash check refuses a wrong file; a tiny test model (or a stubbed embedder trait) keeps CI fast and offline.
9. **V2: fused query in `recall.search` and `wiki.search`.**
   - Tests: the fusion order on fixed rankings, scope still applied, falls back to FTS5 when the setting is off or the model is missing.

## Migration

- **Wiki.** A new folder; nothing moves. An optional one-time action, "Suggest wiki pages from memory", asks the Mono to propose pages from long topic notes. The user accepts each one, and memory is never rewritten automatically.
- **Links.** A new table, backfilled on first start by the indexer in batches.
- **Vectors.** Only in the sidecar, which is rebuildable. Deleting it is always safe.

## Risks

- **Wiki drift and noise.** A Mono writes too much or stale pages. Mitigations: limits, throttles, `superseded`, history and revert, and wiki edits shown in the Mono's activity log.
- **Prompt injection persisted in the wiki.** A Mono copies hostile text from a PR or a web page into a page that later Monos read. Mitigations: nothing is injected into the prompt; pages are fenced as data on read; a Mono edits only its own pages; `by` is recorded; and pages written from external sources are flagged.
- **Secret leakage into pages.** Masking on write, the same as memory. Export to the repo shows a diff first.
- **Regex links are wrong.** False links are low-harm (the "Related" strip), and `source` makes them traceable.
- **Packaging.** `candle` and `sqlite-vec` on Windows and Linux. The brute-force BLOB fallback covers this.
- **Disk and CPU.** The vector index is opt-in, sized in Settings, and can be deleted.

## Open questions for the maintainer

1. Should project wikis also exist for projects with no Mono (written only by the user)?
2. Which embedding model: bge-small (better quality) or MiniLM (smaller and faster)?
3. Is the wiki worth building beside topic notes at all, or should W1 be "share topic notes per project" with the history and export on top?
