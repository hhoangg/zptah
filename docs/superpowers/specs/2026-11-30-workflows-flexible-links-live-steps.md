# Workflows: flexible links and live step sessions - design

Status: direction approved by the owner on 2026-11-30, from the HTML mockup reviewed in the design
session (not checked in). It changes parts of
[`2026-11-27-automations-workflows.md`](2026-11-27-automations-workflows.md); where the two
disagree, this one wins.

## Why

- **Space.** Links always leave a card on the right and enter the next one on the left
  (`graph/scene.rs` `route`, `geometry.rs` `Curve::link` and `back_link`). A card placed above,
  below or to the left of the card it links to gets a link that runs round underneath it. Users
  therefore lay workflows out as one long horizontal band with empty space above and below.
  "Release readiness check" (14 steps) is 2887 x 805 graph pixels laid out that way, against
  1772 x 668 in a 2D layout with links that pick their sides.
- **Sidebar noise and no control.** Every session step adds a session to the sidebar (one folder
  per workflow). While a run goes, the user cannot see what a step's agent does without leaving
  the board, and cannot correct it in time.

## Decisions

| Topic | Decision |
|---|---|
| Link ports | A link may attach to any of the four sides of a card. Each link picks its pair of sides from the relative position of the two cards |
| Link shape | Curves, as today. No orthogonal routing and no path finding |
| Branch names | If and Switch branch names move from fixed ports to a pill at the start of their link |
| Step sessions in the sidebar | Never. They are still ordinary sessions in the store |
| Where a step session is seen | In Runs mode: clicking a session card shows that session's own chat view, or its own TUI pane for a terminal step, beside the canvas |
| Opens as (Chat / Terminal) | Kept on the session step |
| Access | Kept on the session step |
| Folder, Nest under | Removed from the inspector and ignored by the runner |
| Several sessions per card | A collapsible tray under the card lists them |
| Transcripts later | Reachable from the run history, on desktop and on the web app |
| Interrupting a turn | In Auto mode a chat step goes to "Waiting for you" instead of failing |
| Finished step | Read only, with "Continue in a session" |

## 1. Flexible links

### Ports and routing

Everything here is pure geometry in `graph/geometry.rs` and `graph/scene.rs`, tested directly.

- **Candidates.** For each link, try every pair (source side, target side) from
  {right, bottom, top, left}. Keep only pairs where both ports face the other end: the dot product
  of each side's outward normal with the vector to the other port is at least -8 graph px. If no
  pair is left, use right to left.
- **Shape.** A cubic bezier whose control points leave each port along its side's normal, reaching
  `clamp(0.45 * distance, 36, 170)`.
- **Score.** The length of the flattened curve, plus 3000 for every card or frame it crosses (a
  card inflated by 4 px, sampled points only, the two end cards and the frame of an end excluded),
  minus 30 for right to left (so a plain left-to-right flow looks as it does today), plus 60 for
  every link already on that side of that card beyond the first. The lowest score wins. Links are
  scored in edge order, forward links before loops.
- **Spreading.** Links that share a side of a card are spread along it, at
  `0.22 + 0.56 * i / (n - 1)` of the side (the middle for one), sorted by the position of their
  other end along that side.
- **Loops.** A loop edge uses the same rules, plus 800 when it would use a side its forward link
  between the same two cards already uses, so the two never lie on one another. The loop stays
  dashed with its "≤ N rounds" pill at the middle of its curve.
- **Triggers.** A link that leaves the trigger frame uses the frame as its source card, as today.
- **For each.** Links into and out of a For each attach to its frame, on any side.
- **Crossing.** When every candidate crosses a card, Edit mode draws that link in the error tone.
  It does not move cards.
- **Labels.** An If or Switch branch name is a pill on its link at 20% of its length.
- **Edges with the same ends.** Kept apart by the spreading rule.
- **Performance.** Route only the links of the moved card and its neighbours during a drag,
  everything on drop. The router has 16 candidates per link and samples 48 points per curve.

### Editing links

- Connecting stays as it is: drag from an out handle (the right side; one handle per If or Switch
  branch, named) and drop anywhere on the target card (`hit.rs` `drop_target`).
- Out handles show only while the pointer is over the card or the card is selected, so a link that
  now leaves from the bottom does not sit next to an unused handle dot.
- The preview wire while dragging uses the same router against the card under the pointer.
- Link hit testing keeps using the routed polyline (`edge_near`).

### Layout

No automatic layout change. Saved positions stay where they are; the user moves cards.
"Auto-arrange" is not part of this work.

## 2. Step sessions leave the sidebar

### What is hidden

- A session started for a workflow step is never in the sidebar list (`Shell::sidebar_session_ids`),
  the phone or web session catalog (`catalog_sessions`), or the title tabs.
- **Persisted mark.** The session DB gets
  `workflow_step_sessions(session_id TEXT PRIMARY KEY, workflow_id TEXT, run_id TEXT, node_id TEXT)`,
  created with `CREATE TABLE IF NOT EXISTS` like `workflow_event_claims`, keyed by the persisted
  session id. It is written when the step's session row is created, before it is installed. It
  replaces `Shell.workflow_sessions` and `load_workflow_sessions`, which read run files and so lose
  sessions of pruned runs.
- The zap badge goes away with the rows.
- Sessions started before this change stay in the sidebar (their rows are not marked).

### What still works

- The session runs, persists and raises notifications as before.
- A web run page still opens it by id: `mobile_target` serves a session by id without looking at
  sidebar hiding.
- **Chat visibility.** The chat shown on the board counts as shown in `update_chat_visibility`,
  the way the Mono panel's `routed_session` does, so its transcript is not trimmed or hidden while
  watched.
- **Terminal steps** no longer get a background title tab (`place_background_tab`). `sync_tui`
  keeps the TuiSession of a live workflow step alive although it is in no tab, and drops it when
  the step ends and the board no longer shows it.

### Removed settings

- `folder` and `nestUnder` disappear from the session inspector.
- The runner ignores both: no folder filing (`file_in_folder`, the U2 workflow folder), no
  `parent_session_id`.
- The fields still parse in definitions, YAML imports and run files, and stay in the definition
  fingerprint. A definition is not rewritten just to drop them.
- `linkWorkItem` stays.

## 3. The session view in Runs mode

### Placement

- In Runs mode, clicking a session card (or a row of its tray) opens that session in the right
  column instead of the 360 px inspector. The column starts at 580 px, is resizable from its left
  edge between 420 and 900 px, and remembers its width. Esc or the close button goes back to the
  inspector.
- A card that is not a session, or a session card that has not started or was skipped, shows the
  inspector as today.
- The view is the shell's own entity for that session (`mono_ensure_session` for chat; the
  TuiSession for terminal), rendered the way the Mono panel renders `Route::Session`. Nothing is
  copied.

### Step bar

A bar above the view replaces the in-session wait banner (`workflow_wait_banner`) for step sessions:

- zap icon, "<workflow> › <step>", and the session name when the card has several ("Round 2",
  "Attempt 2", the For each item)
- a status chip with the elapsed time
- actions by state:
  - running or needs you: Stop step, Retry
  - Wait for me: Continue, Fail step (as the banner today, disabled while a turn runs)
  - finished: Continue in a session
- close

### Composer and steering

- The composer is the session's own. Its follow-up setting applies: a message sent while the agent
  works steers the turn or queues for after it, and ⌘Enter does the other. A steer that arrives
  while a tool runs is delivered when the tool returns.
- In Auto mode a message queued after the turn keeps the step going for that turn. The step ends
  when the last queued turn ends.
- Tool approvals show as the session's own approval cards.
- A terminal step is typed into directly, like any terminal tab.

### Finished steps

- The transcript is read only: the composer is replaced by "This session finished; messages can no
  longer reach it".
- **Continue in a session** creates an ordinary sidebar session in the step's worktree that
  resumes this conversation (the harness's own resume). It is the only way a step's conversation
  reaches the sidebar.

### Interrupting a turn

- Stopping the turn from the composer of a chat step in Auto mode no longer fails the step
  (today `run_session` fails it with "Stopped by the user."). The step goes to "Waiting for you",
  as with "Wait for me": the user writes a correction, then Continue or Fail step.
- **Stop step** in the step bar fails the step as today.
- A terminal step cannot tell an interrupt from the end of a turn (`TuiTurn::hear`), so it is
  unchanged.

### Retry

**Retry** stops the step's turn and starts the step again with its prompt in a new session (a new
attempt). The node keeps its earlier sessions in `interrupted_sessions` (renamed in the UI as
attempts). Downstream nodes that already ran are not affected; a retry is offered only while the
run is still running. There is no retry today; this adds it to the runner.

### Notifications

A "needs you" notice for a step session (a tool approval, Wait for me) opens the Workflows board in
Runs mode on that run, with the card selected and its session open. It does not open the session in
a workspace tab.

### Worktree

- The run bar above the canvas shows the run worktree (branch, base, Open in terminal, and Remove
  worktree… once the run ended).
- The session view's header line shows the session's own worktree (the run's, a For each item's,
  or the step's own).

## 4. Several sessions per card

### When it happens

- loop rounds of a node with "Reuse the session" off (`RoundRecord.session_id`)
- attempts: `interrupted_sessions` after a resumed run, and Retry
- For each items are not in this list: each item already has its own lane (up to 4 items;
  more become item tabs, as today), so a lane card stands for one item's sessions

### The tray

- It hangs under the card, built like the composer's ledge card (`composer_shelf::card`) turned
  downwards: inset 8 px from the card's sides, 10 px rounded bottom corners, a faint border with no
  top edge, the ledge fill.
- **Header (closed, 30 px).** The active session:
  - the first that needs you, else the one that runs, else the newest
  - a spinner when it runs, else a status dot
  - its name, its status in the muted tone (the warning tone when it needs you) and its duration
  - a count pill and a chevron
- **Open.** One row per session, newest first, with a status dot, name and duration or status; the
  open session is highlighted. The header toggles it, a row opens that session.
- Outside a For each the open tray lies over the canvas with a shadow; links attach under the closed
  tray, so they do not move when it opens. In a lane the tray takes room in the lane.
- The tray exists only in Runs mode and only for cards with two or more sessions. With one session
  the card itself opens it.

## 5. Run history and the web app

- Every step session stays reachable from its run: the card, its tray and the run details list
  `session_id`, the rounds' sessions and `interrupted_sessions`.
- **Open session in run details.** It resolves the persisted id through `workflow_local_id`.
  Today it parses the persisted string as a number, which fails for shared-DB and `remote:` ids.
- **Web app.** The run page keeps its "Open session" links; `workflow_links` also covers
  `interrupted_sessions`. Hidden step sessions are served by id and stay out of the phone and web
  session list. The web app stays read only: no steering from the web in this work.
- **Retention.** Pruning a run (the newest 20 are kept) does not delete its sessions in this work.
  They stay marked, so they stay out of the sidebar. Deleting them is a later, separate change with
  its own review, because it deletes data.

## Changes to the 2026-11-27 spec

- "Canvas: left to right" → links on any side (section 1).
- Session `folder` and U2 "one folder per workflow" → removed (section 2).
- "Sessions started by a workflow get the zap badge" → no sidebar rows (section 2).
- "Wait for me": the banner is in the step bar of the session view in Runs, not inside a sidebar
  session (section 3).
- "Approvals of workflow sessions appear in the session itself" → in the session view in Runs
  (section 3).

## Phases (one PR each)

1. **Flexible links.** Router, spreading, branch pills, loops, hover-only out handles, preview
   wire, crossing tone. Board only, no data changes.
2. **Step sessions leave the sidebar, session view in Runs.**
   - `workflow_step_sessions`, the sidebar, catalog and title-tab filters, and the zap removal.
   - Folder and Nest under removed.
   - TUI keep-alive without a background tab.
   - The session view beside the canvas, the step bar replacing the banner, chat visibility.
   - Notice routing and the run details id fix.
3. **Trays.** The tray for rounds and attempts, `interrupted_sessions` in run details and web
   links.
4. **Control.** Interrupt to "Waiting for you", Retry, and Continue in a session.

Phase 1 is independent. Phases 3 and 4 need phase 2.

## Testing

As in `CLAUDE.md` "Developing the native app": one pass of the related tests per task with the
`native-dev` profile, Linux-portable tests, `secondary-` keystrokes.

- **Geometry:**
  - side choice for cards right of, left of, above and below the source
  - no candidate crossing a card when a clear pair exists
  - the crossing flag when none exists
  - spreading order
  - a loop not sharing its forward link's side
  - the right-to-left preference for a plain row
- **Sidebar:**
  - a marked session is not in `sidebar_session_ids`, the catalog or the title tabs, and survives a
    restart and a pruned run
  - an unmarked old one still shows
- **Runs view:**
  - clicking a session card opens its view
  - Esc closes it
  - a TUI step stays alive with no tab
  - the step bar's Continue and Fail step act as the banner did
  - a notice opens the board
- **Trays:** the active-session pick order, toggle, and row selection.
- **Control:**
  - interrupt in Auto mode leads to waiting
  - Retry adds an attempt
  - Continue in a session creates a sidebar session that resumes the conversation
