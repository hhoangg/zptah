# Mono Browser: every Ardia command through the gate - design

Status: design spec. No code. Date: 2026-12-02. Native app only.

Builds on `2026-11-27-ardia-browser.md` (the Ardia backend, its gate, risk and approvals) and on the
Full auto level (#133, `BrowserLevel::FullAuto`, `trust.rs:54`). It changes one decision of that
spec: the tool set is no longer a short list picked for safety. Safety moves to the gate's checks,
and the tool set grows to everything Ardia can do.

Abbreviations: `B` = `crates/monocode-core/src/mono/browser.rs`, `BD` =
`crates/monocode-core/src/mono/browser/`, `AU` = `BD/ardia/upstream/`, `GPUI` =
`crates/monocode-gpui/src`. The earlier spec is "the Ardia spec". `file:line` citations are of
`main` at commit `d50bb303`.

## 1. Summary

Owner decision (2026-12-02): a Mono may use every command that Ardia supports (clicking by
coordinates with `ardia browse mouse`, drag, hover, key chords, tab management, and the rest).
Security is handed to another layer instead of hard-blocking commands, because a hard block limits
Ardia's power. Trigger: a Mono could not click a `div` with a background image (it has no `ref` in
the snapshot, so `browser_click` cannot name it) and could not use `ardia browse mouse` because the
gate does not expose it and the shell is denied.

The other layer is the one that exists: the gate. It stays the only path to Ardia. What changes:

1. **Every Ardia command is a gate tool**, typed, and every tool has a **class** (section 4). The
   class decides what the gate checks, at which trust level the call runs, and when it asks.
2. **Coordinates are resolved before they are classified.** A click, hover or drag at `x,y` is
   classified as if the element at that point had been clicked (section 6).
3. **Nothing is "unavailable" for being powerful.** The three tools that never run today
   (`browser_route`, `browser_unroute`, `browser_resize`) become "always ask" with their own card
   text. Full auto still asks for them (section 5).
4. **A command the gate does not know** becomes an ask card with the verbatim command, never a
   silent refusal and never auto-approved at any level (section 8).
5. **The snapshot gets refs for clickable things that have no role**, which is the root cause of
   the trigger case (section 7).
6. **The shell deny rule stays** as a guard against going around the gate. It costs no capability,
   because the gate now covers every command (section 12).

What does not change, and is the value of the gate: the site classifier (bank, payment, sensitive
sites), origin rules, taint and prompt-injection tracking, approval cards, grants, audit and Stop.
A raw shell `ardia` would skip all of it, so the gate remains the only path.

### What this spec cannot settle

The sandbox that wrote this spec has no Ardia, and `ardia` was not run. The official command list
is not available, so section 3 lists only what the repository proves (code, fixtures, specs) and
marks the rest. `ardia browse mouse`, `drag` and any key-chord semantics are known from the owner's
words only: the repository has no use of them (`grep` for `browse mouse`, `elementFromPoint`,
`drag` finds nothing in `BD` or the specs). The design is made to survive that gap through section 8
(unknown commands ask) and a spike (section 17, phase 0). Section 19 lists what to confirm.

## 2. Current state (verified on main)

- **The tool set is fixed.** `TOOLS` is 14 read tools and `ACT_TOOLS` is 10 act tools
  (`BD/ardia/upstream.rs:68-97`). The MCP tool definitions are in `upstream.rs:1619-1660`. The act
  tools are `browser_click`, `browser_type`, `browser_fill`, `browser_press`, `browser_select`,
  `browser_check`, `browser_hover`, `browser_upload`, `flow_run`, `flow_save`. Each takes a snapshot
  `ref` (`AU/act.rs:117-229`, `build_plan`), never coordinates.
- **Some tools never run.** `ALWAYS_BLOCKED_TOOLS = ["browser_route", "browser_unroute",
  "browser_resize"]` (`B:40`). `Policy::evaluate` denies them first (`BD/gate.rs:219-221`), and
  `disabled_tools_ardia_for` lists them for the harness at every level (`BD/trust.rs:149-152`). The
  stated reasons are that routes would outrank the origin rules and a resize reshapes the user's
  real window (`B:36-39`).
- **ReadOnly turns every act tool off.** `Policy::evaluate` denies `ACT_TOOLS`, the approval tool
  and `browser_tabs adopt_active` (`BD/gate.rs:222-236`), `offers` hides them (`gate.rs:242-248`),
  and the harness disables them by name (`trust.rs:153-157`).
- **`browser_upload` is conditional.** Off when there is no private folder for copies
  (`gate.rs:226-228`, `B:68-71`, `AU/uploads.rs:26`).
- **Unknown tool names are refused** by name: `"{tool} is not an available browser tool."`
  (`gate.rs:223-225`). That is the "silent refusal" this spec removes for commands.
- **The shell is closed by a guard, not a boundary.** `SHELL_DENY = "Bash(ardia:*)"` (`B:34`) is
  added to Claude's disallowed list (`B:521`). Codex has no per-command deny and is only told not
  to. `BD/ardia/shell.rs:1-4,37` flags a shell command that runs `ardia` (wrappers, `sh -c`,
  `$(...)`) in the audit.
- **What the gate checks per act** (the value to keep): a fresh scoped read of the target
  (`AU/act.rs:491-560`, `act_tool`; `fresh.rs`), the shared classifier (`BD/risk/`,
  `trust.rs` `TrustState::evaluate`), origin rules before and after (`gate/origins.rs`), taint and
  injection (`defense.rs`, `AU/act.rs:304-318`), approval cards (`trust/approval.rs`, `copy.rs`),
  conversation grants (`trust/grants.rs`), audit rows (`trust/audit.rs:67-121`) and the cleanup of
  stray windows and popups (`AU/popups.rs:201-214`, `watch_before` and `watch_after`).
- **Full auto** (#133): the categories that still ask are those of `full_auto_asks`
  (`BD/risk/decide.rs:68-79`: payment, credential entry, sensitive site, account security, soul
  rule, injection, tainted), plus a banking or payment site and taking over the user's tab
  (`trust.rs:127-135`, `answers_itself`).
- **Refs.** A ref comes from `snapshot`, which shows role and name only; an element with no role
  has none (Ardia spec section 12b "Refs and fields"). An act only runs on refs from a snapshot the
  Mono took (`AU/act.rs` `NEVER_SEEN`).
- **The gate already sends its own fixed scripts** with `eval --isolated` (`AU/focus.rs:16`,
  `FOCUS_SCRIPT`), parses the page-controlled reply strictly and never shows it to the Mono. The
  fake page rejects any `eval` that is not `--isolated` or not that script
  (`BD/ardia/fake_page.rs:205-215`). Section 6 reuses this pattern.

## 3. Ardia commands known from the repository

Sources: the Ardia spec (sections 1, 5, 12b), the gate code, and the recorded fixtures in
`BD/ardia/fixtures/`. **This is not Ardia's full list.** The official list was not available when
this spec was written. Every row not backed by a citation is "to confirm" and is repeated in
section 19.

`ardia browse` (agent-browser's command set, Ardia spec line 17), always as
`ardia browse --session S --json <cmd> [flags] -- <values>` (Ardia spec line 596):

| Command | Seen in | Today |
|---|---|---|
| `open`, `back`, `forward`, `reload` | `AU/flow_model.rs:432-449`, fixtures `browse_open`, `browse_back`, `browse_forward`, `browse_reload` | tools (read tier) |
| `snapshot [-i] [-s css]` | `AU/read.rs:371,571`, fixtures `browse_snapshot*` | tool |
| `read`, `get text`, `get url`, `get title`, `get attr`, `get count` | Ardia spec 5, 12b; fixtures `get_attr_*`, `browse_get_*` | `browser_read`, internal |
| `screenshot`, `console`, `errors`, `scroll` | fixtures `browse_screenshot`, `browse_console`, `browse_errors`, `browse_scroll` | tools |
| `click`, `check`, `uncheck`, `hover`, `fill`, `type`, `select`, `press`, `upload` | `AU/act.rs:117-229` | tools (ref only) |
| `dblclick` | `AU/flow_model.rs:426,437` (as a flow step verb) | not exposed |
| `find <by> <value> <verb> ...` | `AU/flow_model.rs:277,302,436,891` (flow step shape) | not exposed |
| `keyboard type <text>` | Ardia spec line 641; `AU/flow_model.rs:905-915` | not exposed |
| `wait` | `AU/flow_model.rs:445`; Ardia spec 12b (`wait` recorded in flows) | not exposed |
| `form` (fields and submit buttons) | Ardia spec 12b; fixture `browse_form_login` | internal |
| `eval [--isolated] -- <script>` | `AU/read.rs:218`, `focus.rs` | internal, fixed script only |
| `cdp [--target T] [--param p] -- <Method>` | `AU/act.rs:1710`, `AU/popups.rs:160,351` | internal, two fixed methods |
| `tab list`, `tab <id>`, `tab new`, `tab close`, `window new`, `read <url>`, `read-urls`, `click --new-tab` | Ardia spec 12b "Tabs and profiles" | `tab list` and `tab <id>` internal; the rest are never sent (they open tabs in the wrong profile) |
| `flow list/show/run/save/steps` | Ardia spec 7, 12b; fixtures `flow_*` | `flow_*` tools |
| `fill-otp` | `AU/flow_model.rs:448` | never (blocked by design) |
| `batch`, `pushstate`, `js`, `script`, `addinitscript`, `removeinitscript` | `AU/flow_model.rs:452-453` (step kinds the flow check treats as scripts) | not exposed |
| `mouse`, `drag` | **owner's words only**, nowhere in the repository | to confirm |
| network routing (`browser_route` family), storage, cookies | named as "not exposed" in Ardia spec line 227; the Ardia command names are not in the repo | to confirm |
| dialogs (JS alert, confirm, prompt, beforeunload) | not in the repo (`dialog` appears only as an ARIA role, `AU/page.rs:171`) | to confirm |

`ardia call <method>` (the control socket, protocol 4): `hello`, `profiles.list`, `windows`,
`windows.switchProfile`, `tabs.list`, `tabs.hold`, `tabs.release`, `settings.get`
(`BD/ardia/controller.rs:901,1152`, fixtures `hello`, `profiles`, `windows*`, `tabs_*`). The Ardia
spec also names `tabs.input`, `tabs.diagnostics`, history, bookmarks, downloads, `apply`
(lines 20-22, 185) without their shapes. `ardia tabs open|close` (`runner.rs:600-615`) and
`ardia events` (`controller.rs:713`) are used internally.

Exit codes and error codes (Ardia spec 12b "Output and exit codes"): 0 ok, 1 refused or failed, 2
unreachable; codes include `unknown_command`, `unknown_ref`, `stale_ref`, `vocab_superseded`,
`not_visible`, `tab_asleep`. The code `unknown_command` is how the gate learns that a Ardia build
lacks a command (section 11).

## 4. Command classes

Every gate tool belongs to exactly one class. The class is data in one registry (section 9), not
scattered `if` chains.

| Class | Id | What it is | Examples |
|---|---|---|---|
| Read | `read` | Reads or moves the view; changes no page state | snapshot, read, get, screenshot, console, errors, scroll, wait, find (locate only), flow list/show |
| Navigate | `navigate` | Loads an address in the session's own tab | open, navigate, back, forward, reload, tab new (own) |
| Act | `act` | Changes a page through an element the gate can name | click, type, fill, select, check, hover (ref), press (with a ref or a read focus) |
| Pointer | `pointer` | Acts at coordinates | mouse click, move, down, up, wheel, double click, right click, hover at x,y, drag |
| Key chord | `chord` | Keys with modifiers | `Control+a`, `Meta+w`, `F12` |
| File | `file` | Moves files | upload, download, flow save |
| Own tabs | `own_tab` | Tab and window actions on tabs the gate opened | list, select, close, bind |
| User tabs | `user_tab` | Anything that reaches a tab or window the user owns | adopt, list all tabs, focus, close, move, resize the user's window |
| Power | `power` | Runs code or changes the browser's behavior | eval, cdp, network route and unroute, storage and cookie writes, init scripts, devtools |
| User data | `user_data` | Ardia's own data of the user | history, bookmarks, downloads list, profiles, settings |
| Flow | `flow` | Replays recorded steps | flow run (existing policy, Ardia spec section 7) |
| Unknown | `unknown` | A command not in the registry | anything Ardia adds later |

The classes `read`, `navigate`, `act`, `file` (upload) and `flow` keep their current policy exactly
(Ardia spec sections 5-7); only the tool list grows inside them. New policy is for `pointer`,
`chord`, `own_tab`, `user_tab`, `power`, `user_data` and `unknown`.

## 5. Trust levels per class

"Ask" means an approval card through the existing queue (`trust/approval.rs`). "Risk" means the
shared classifier decides: it asks for the reasons of Ardia spec section 6 and otherwise runs. "Deny"
means the gate refuses with a tool error that tells the Mono what level would allow it.

| Class | ReadOnly | Act | Full auto |
|---|---|---|---|
| `read`, `navigate` | run | run | run |
| `act` | deny | risk | risk, risky steps approved by the level (as today) |
| `pointer` | deny | risk on the resolved element; unresolved asks (section 6) | same, plus unresolved asks (section 6.4) |
| `chord` | deny | by chord table (section 10) | same table; the "browser shortcut" rows still ask |
| `file` (upload) | deny | always ask, no grant (as today) | as today (always ask) |
| `own_tab` | list only | run | run |
| `user_tab` | deny | always ask, never granted | **always ask**, never granted |
| `power` | deny | always ask, never granted | **always ask**, never granted |
| `user_data` | deny | always ask; a grant for the conversation only for a read of bookmarks or history titles, never addresses with queries | always ask |
| `flow` | deny | as today | as today |
| `unknown` | deny | always ask, verbatim, never granted | **always ask**, never granted |

Rules behind the table:

- **ReadOnly never gains power.** A command that can change anything is denied at ReadOnly, exactly
  as the act tools are today (`gate.rs:231-236`). An unknown command is denied there too: the gate
  cannot know that it only reads. The refusal says so and names the level that would let the user
  decide.
- **Always ask is a tier, not a category of the classifier.** It is `Tier::Always` (`trust.rs:180`,
  letter `K`), which exists and is unused by the Ardia path. The card cannot be answered by a level,
  by a conversation grant or by `browser_declare_intent`.
- **Full auto stays honest.** `answers_itself` (`trust.rs:127`) returns false for these cards. To
  keep it and the warning text true, the new reasons are added to `full_auto_asks` and to
  `never_granted` (`risk/decide.rs:50,68`), and `FULL_AUTO_WARNING` and `explanation()`
  (`trust.rs:110-119`) are updated to name them.
- **Four new categories**, so audit rows and cards can say why: `power_tool`, `user_browser`
  (user tabs, user windows, user data, a chord that acts on the browser itself),
  `unknown_command` and `blind_pointer` (a coordinate action whose element could not be resolved).
  `Category::parse` and its `ALL` array grow from 15 to 19 (`risk.rs:48`); old rows keep reading.
- **The Mono's own `declared_risk` still only adds questions** (`upstream.rs:1625`).

## 6. Coordinate actions

The new tools (section 9): `browser_mouse` (`move`, `click`, `double_click`, `right_click`,
`down`, `up`, `wheel` at `x,y`), `browser_hover` extended with `x,y` as an alternative to `ref`,
and `browser_drag` (`from` and `to`, each a `ref` or `x,y`). They run `ardia browse mouse` and the
drag command (names and arguments to confirm, section 19).

### 6.1 Resolve before classify

The gate asks the page what is at the point, the same way `FOCUS_SCRIPT` asks what has the focus:

1. `x` and `y` are validated: finite numbers, inside the viewport (the viewport size comes from the
   same script), never text. They are formatted by the gate into a **fixed script**
   (`POINT_SCRIPT`): no part of it comes from the Mono except the two numbers, which are printed as
   numbers, never interpolated as text.
2. The script runs with `eval --isolated` (never in the page's world, Ardia spec 12b) and does
   `document.elementsFromPoint(x, y)`. It returns a JSON string with, for the top element and the
   nearest interactive ancestor: tag, `role`, `aria-label`, visible text (80 chars), `type`,
   `autocomplete`, `name`, resolved `href`, `target`, the form index and resolved `formAction`
   (and the submit button's text), `disabled`, `pointer-events`, `cursor`, the bounding rect, the
   viewport size, and flags: `iframe` (the top element is a frame), `shadow` (a shadow host),
   `canvas`, `covered` (the top element is not the interactive one: an overlay sits on it), `cross`
   (a cross-origin frame, which the script cannot read).
3. The reply is page-controlled text: parsed strictly, clipped, never shown to the Mono except as
   cleaned label text on the card. A reply that does not parse is "unresolved".
4. The result becomes `ElementSignals` through the same builder as a ref (`AU/fresh.rs:479`
   `element_signals`) and the same path decides it (`AU/act.rs` `evaluate`, `decide`). A link has its
   `href` checked against the origin rules, a submit control its form `action`, a field its kind
   (password and one-time code stay blocked), a button its name against the risk lexicon. Nothing in
   the classifier is new: the point is turned into the inputs it already takes.

### 6.2 What counts as "can tell"

The gate can tell when the top element is a known element (not a frame, not a shadow host, not a
canvas), the script replied, and the element is the one a click would reach (`covered` is false, or
the covering element is itself resolved and is the one judged: the gate classifies the **top**
element, because that is what receives the click).

### 6.3 Overlap, frames and covered elements

- **Covered element.** A transparent overlay over a "Pay" button receives the click, not the
  button. The gate classifies the top element. If the top element is an overlay with no name and
  no text over an element that would be risky, the point is treated as unresolved (6.4): an
  invisible full-page layer is the standard clickjacking shape.
- **Iframe.** `elementsFromPoint` stops at the `<iframe>`. For a same-origin frame the script can
  descend with `contentDocument` once, and resolves the inner element; for a cross-origin frame it
  cannot, so the point is unresolved. The card names the frame's origin. The frame's origin is also
  checked against the blocked and allowed origins before the click (the user's blocked list must
  not be reachable by clicking inside a frame).
- **Shadow DOM and canvas.** Unresolved unless the script can open the shadow root (open mode).
- **Out of the viewport.** Refused ("scroll to it first"), never asked: Ardia's window chrome is
  not a page element and a click there is not a page action.

### 6.4 When the gate cannot tell: ask

An unresolved point is `blind_pointer`. At Act it asks. At Full auto it asks too, because with no
element the gate has no signal at all (a sensitive site, a payment button, a delete, a send), which
is exactly what Full auto's remaining asks protect against. Two softeners so a map or a design app
is not one card per click:

- the card offers "allow clicks like this in this conversation", a grant keyed by the **tab's origin
  and the frame or canvas origin** (not by coordinates), never on a site the classifier marks
  sensitive, and never after an injection was detected in the run (the grant covers only the same
  `pointer` class in that frame);
- a read of the page (`browser_snapshot` or `browser_screenshot`) since the last navigation is
  required before any coordinate action ("blind click" guard, the equivalent of `NEVER_SEEN` for
  refs): a Mono cannot click coordinates on a page it has not looked at.

### 6.5 Check at action time (TOCTOU)

The page can change between the classification and the click: a modal opens, a layout shifts, an
ad is inserted under the point. So the gate does, in this order:

1. resolve (6.1), classify, ask if needed (the card can wait minutes);
2. **after the card and immediately before the command**, resolve again and compare an identity of
   the element: tag, role, name, href, form action, rounded rect, and the order of the
   `elementsFromPoint` chain. If it differs, the call fails with the existing text "the element
   changed, take a new snapshot" (`fresh.rs:16`) and nothing is sent;
3. send the one Ardia command (for a click, `mouse` at the point; a command that moves first and
   clicks second is sent as two commands with the check between them, if Ardia has no single
   click-at command: to confirm);
4. read the tab URL after, as every act does today (origin check "detected after", Ardia spec
   section 5), and clean up stray windows and popups (`AU/popups.rs`).

A short window remains between the second resolve and the command, and the gate says so (section
13). It is the same class of window the extension-era design accepted for refs; the after-the-fact
origin check and the popup cleanup bound the damage.

### 6.6 Drag

`browser_drag` resolves **both** endpoints (6.1) and the call is classified as the stronger of:

- the **press** at the source as a click on the source element;
- the **drop** at the target as what dropping there does: onto a text field it is typing the dragged
  data (taint applies, section 11); onto a file input or a drop zone it is `upload` (always ask,
  no grant, the existing upload card; a drag cannot carry a file the gate has not staged, so a
  drag from the user's desktop does not exist, only page-to-page drags); onto a draggable list it is
  a reorder (a plain act).
- A drop whose target is unresolved asks as `blind_pointer`. A drag whose end point is outside the
  viewport is refused: it would leave the page (to the tab strip, the bookmarks bar or the desktop).
- A drag that crosses origins (the source frame's origin differs from the target frame's) is
  treated as `tainted` data movement: it asks like typing read data on another site.

## 7. Snapshot: refs for clickable elements without a role

**Root cause of the trigger case.** `snapshot` lists accessibility nodes, so a `div` that is
clickable only by a handler or `cursor: pointer`, or an element whose only content is a background
image, has no role and no ref. The Mono can see it in a screenshot but has no way to name it.

Two layers, so the fix does not depend on a change in Ardia.

1. **Ask Ardia first (phase 0).** Whether `ardia browse snapshot` has an option that includes
   cursor-interactive or clickable elements is not known from the repository. Agent-browser, whose
   command set Ardia follows, is believed to have one; **not verified**, to confirm. If Ardia has
   it, the gate passes it (a constant flag, `snapshot -i <flag>`) and the elements get normal `eN`
   refs, which keep every existing guarantee (stable refs, `stale_ref` errors, `NEVER_SEEN`).
2. **Gate-side candidates (phase 1, always).** After `snapshot -i` the gate runs one fixed
   `eval --isolated` script (`CLICKABLE_SCRIPT`, same rules as `FOCUS_SCRIPT`: no input from the
   Mono or the page, strict parse). It returns up to 80 candidates: visible elements with
   `cursor: pointer`, a `tabindex >= 0`, an `onclick` attribute, a role-less `div`, `span`, `li`,
   `img` or `svg` with a background image, that are **not inside an element that already has a
   ref**. Each has tag, visible text or `aria-label` or `title` or `alt` (80 chars), the rect and a
   centre point. The gate numbers them `g1`, `g2`, ... and appends them to the snapshot text:
   `- clickable "Add to cart" [ref=g3] (div, 120x40)`.
   - The label is page text: it passes `strip_invisible`, `redact_secrets`, the fence and the
     injection scan like the rest of the snapshot (`defense.rs`).
   - Acting on `g3` is a **pointer action** at the candidate's centre: it goes through section 6
     (resolve, classify, ask, re-check, click), so the gate never trusts the candidate list for the
     decision, only as a handle. The refs belong to the snapshot epoch (a navigation or reload
     invalidates them, with the same "take a new snapshot" text).
   - `browser_click`, `browser_hover` and `browser_drag` accept `g` refs. Other tools (`type`,
     `fill`, `press` with a ref) do not: a role-less div is not a field.

The cost is one `eval` per snapshot, counted against the call's work budget (`gate.rs:75`). When
the script fails or `eval` is unavailable, the snapshot is returned unchanged with a note that
role-less elements are not listed.

## 8. Unknown commands

Ardia adds commands over time. A command the registry does not contain must not vanish and must
not run silently.

- **One generic tool**, `browser_command`: `{family: "browse" | "call", command: string, args:
  string[], purpose}`. It is the only tool whose class is data-driven (`unknown`).
- **The gate looks the command up in the registry first.** If it is known, the call is routed to
  the typed handling of that command (so the generic tool cannot be used to bypass the typed
  checks: `browser_command {command: "click", args: ["@e1"]}` is classified exactly as
  `browser_click`, or refused with "use browser_click" when the typed form needs arguments the
  generic form cannot carry).
- **If it is unknown**, the call is `unknown_command`: `Tier::Always`, Act and Full auto ask,
  ReadOnly denies. The card shows the **verbatim** command line as the gate will run it
  (`ardia browse --session <s> --json <command> -- <args>`), each argument on its own line, with
  the tab's site, and the line "zptah does not know this command, so it cannot tell what it
  does." There is no conversation grant and no "do not ask again".
- **The argument rules of the current gate still apply** (`runner.rs:90-135`, `plain_value` and
  `literal_value`): no leading `-`, no control characters, limits on length, everything after `--`.
  `command` itself must match `^[A-Za-z][A-Za-z0-9._-]{0,63}$`, so a Mono cannot smuggle a flag or a
  second subcommand through it. For `family: "call"` the method matches the same pattern and the
  parameters are a JSON object (size-limited).
- **Output of an unknown command is data**: cleaned, fenced, scanned and tainted like a page read.
- **After the run**, the origin check "detected after" runs as for any tab-affecting call.
- **Discovery.** If Ardia can list its commands (phase 0 checks `ardia browse --help`, a `commands`
  call or similar), the gate reads that list once per Ardia version to warn in the Browser tab
  "Ardia has commands zptah does not know yet" and to give the registry a test that fails when the
  list and the registry drift apart (section 16).

## 9. Registry and tool list

One table in a new module `BD/ardia/commands.rs` replaces `TOOLS`, `ACT_TOOLS` and `ALWAYS_BLOCKED_TOOLS`
as the source of truth. A row: tool name, `ardia` argv shape, class, argument schema (the MCP tool
definition), whether it resolves a target (ref, `g` ref or point), which classifier inputs it
builds, and the level table of section 5 as data. `Policy::evaluate`, `Policy::offers`,
`disabled_tools_ardia_for` and the MCP `tools/list` are generated from it, so a tool cannot be listed
at a level the table does not allow and a tool cannot exist without a class (a test enforces both,
section 16).

New tools, by phase (names `browser_*` kept, Ardia spec section 5):

| Tool | Class | Ardia command | Phase |
|---|---|---|---|
| `browser_mouse` | pointer | `mouse ...` (to confirm) | 1 |
| `browser_drag` | pointer | drag (to confirm) | 1 |
| `browser_hover` (adds `x,y`, `g` ref) | pointer or act | `hover` | 1 |
| `browser_click` (adds `g` ref, `double`, `button`) | act or pointer | `click`, `dblclick` | 1 |
| `browser_command` | unknown | any | 2 |
| `browser_press` (chords) | chord | `press` | 2 |
| `browser_keyboard` | act | `keyboard type` | 2 |
| `browser_get`, `browser_find`, `browser_wait` | read | `get`, `find` (locate), `wait` | 2 |
| `browser_dialog` | act | dialog command (to confirm) | 2 |
| `browser_tabs` (more actions) | own_tab, user_tab | `tab ...`, `tabs.*` | 2 and 3 |
| `browser_resize`, `browser_window` | power or user_tab | window commands (to confirm) | 3 |
| `browser_route`, `browser_unroute` | power | network routing (to confirm) | 3 |
| `browser_eval`, `browser_cdp` | power | `eval`, `cdp` (the Mono's, not the gate's fixed ones) | 3 |
| `browser_storage`, `browser_cookies` | power | storage and cookies (to confirm) | 3 |
| `browser_history`, `browser_bookmarks`, `browser_downloads` | user_data | `ardia call` methods (to confirm) | 3 |

The gate's own internal uses of `eval` and `cdp` (`FOCUS_SCRIPT`, `POINT_SCRIPT`,
`CLICKABLE_SCRIPT`, `Target.getTargets`, `Page.getNavigationHistory`, `Target.closeTarget`) stay
internal and fixed. The Mono's `browser_eval` and `browser_cdp` are separate tools with their own
class and card; the fake page keeps refusing any `eval` that is not one of the fixed scripts unless
the test asks for the Mono's tool (section 16).

## 10. Key chords and the clipboard

`browser_press` already accepts a `key` that may be a chord and the gate already classifies Enter,
Space, Delete, printable keys and paste (`AU/fresh.rs:378-451`: `chord_key`, `chord_modifiers`,
`is_printable_key`, `is_submit_key`, `is_delete_key`, `is_paste_chord`, `key_text`). Phase 2 adds a
**chord table** next to them, data-driven and covered by pure tests:

| Chord kind | Examples | Class and decision |
|---|---|---|
| Plain and Shift keys, navigation, editing (arrows, Home, End, PageUp/Down, Backspace, Delete, Tab) | `a`, `Shift+Tab`, `ArrowDown` | as today |
| Select all, undo, redo, find in page | `Control+a`, `Control+z`, `Control+f` | act, plain |
| Copy and cut | `Control+c`, `Control+x` | act; **writes the system clipboard if Ardia shares it** (to confirm). Asks once per conversation ("this overwrites what you have copied"), grant for the conversation |
| Paste | `Control+v`, `Shift+Insert` | as today (text the gate never sees: judged as typing); plus: asks when the focus is a field the typing rules would ask about, since the clipboard may hold a password the user copied |
| Browser shortcuts that act on tabs and windows | `Control+w`, `Control+t`, `Control+n`, `Control+Shift+n`, `Control+Shift+t`, `Control+Tab`, `Control+1..9`, `Meta+w`, `Meta+q`, `Alt+F4`, `Control+Shift+Delete` | `user_browser`: **always ask**, never granted, at every level above ReadOnly |
| Browser shortcuts that open tools or other pages | `F12`, `Control+Shift+i`, `Control+Shift+j`, `Control+Shift+c`, `Meta+Alt+i`, `Control+u`, `Control+l`, `Control+d`, `Control+h`, `Control+j`, `Control+p`, `Control+s`, `Alt+Left`, `Alt+Right` | `power_tool` or `user_browser`: always ask, never granted |
| Any modifier chord not in a row above (`Control`, `Meta` or `Alt` with a key) | `Control+q` | `unknown_command` semantics: always ask |

Whether `ardia browse press` goes to the page only (as a CDP key event, where the browser's own
shortcuts do not fire) or to the browser UI is **not known** (section 19). The table does not wait
for the answer: it classifies by what the chord would do **if** the browser handled it, so it is
safe in both cases, and the card says "may be handled by Ardia itself". If the spike shows that
chords reach the page only, the shortcut rows may be relaxed by a later decision of the owner.

Other clipboard commands, if Ardia has them, are `unknown` until added to the registry. The gate
never reads the clipboard back to the Mono without a card.

## 11. Taint, injection and audit

**Taint and injection** keep the Ardia spec's rules (section 6, "Approval policy"):

- Every reply of a new tool that carries page data (get, find, eval, cdp, storage, cookies,
  history, unknown commands, the labels of `g` refs) passes `strip_invisible`, `redact_secrets`,
  the injection scan and the fence, and marks the turn as having read (`note_read`,
  `AU/act.rs:304`). A detected injection flags the run (`flag_injection`).
- After an injection, pointer actions on an unresolved target ask without a grant, a drag or key
  chord that moves text asks, and `browser_command`, `power` and `user_data` stay always-ask as
  before. Plain resolved clicks do not ask, as for refs.
- Data read on one site and put in another by a **drag**, a **paste** or `browser_keyboard` is
  `tainted` exactly like typing it (never granted).
- `browser_eval`, `browser_cdp`, `browser_storage` and `browser_cookies` are the sharpest
  exfiltration and persistence tools, so besides the always-ask card the **result** is treated as
  read data, and the **script text** is checked for a literal address on a blocked origin (a
  "blocked origin appears in the script" line on the card; a hit is not a refusal, it is shown).

**Audit.** Rows keep `DecisionAudit` (`trust/audit.rs:107-121`) and gain:

- `command`: the Ardia command and the class (`pointer`, `power`, ...), so the activity log can
  group by class;
- `resolved`: for a pointer action the element it hit (tag, role, name, href host), and the point;
- `verbatim`: for `unknown` and `power` calls, the argv as sent, clipped to 2,000 characters and
  passed through `redact_secrets`. Typed values stay masked (`typed_summary`);
- the tier letter `K` for always-ask rows, which exists (`trust.rs:180`) and was unused here.

`AuditDecision` keeps its values (`Auto`, `FullAuto`, `AskedAllowedOnce`, `AskedDenied`,
`AskedTimeout`, `Blocked`, `Invariant`, `Stopped`). `FullAuto` never appears on an always-ask row,
because the level does not answer it.

## 12. The shell stays closed, and nothing is lost

`SHELL_DENY` (`B:34,521`) and the audit flag of `shell.rs:37` stay unchanged. They are a guard
against going around the gate, not a boundary: Codex only gets a sentence, and a Mono can wrap a
call in a form the detector misses (Ardia spec section 1, decision 2; Ardia has no per-caller
Control, Ardia spec 12b). This costs no capability once the registry and the generic tool
(section 8) exist, because every command the shell could run has a gate path with a card where
needed. The Mono's instructions (`B:797-834` area, `soul_rules.rs`) change in three ways: they list
the new tools, they say "there is no command you need the shell for: use `browser_command` and the
user will be asked", and they stop saying that route, unroute and resize are unavailable.

The honest limit stays: while Ardia runs with Control on, any local process can drive it. The
Browser tab keeps saying so (Ardia spec section 13).

## 13. Threats and mitigations

| Threat | What it does | Mitigation |
|---|---|---|
| **Coordinate click on a covered or overlapping element** | A transparent layer sits over a risky control (clickjacking), or the gate judges the control below | The gate classifies the **top** element of `elementsFromPoint`; an unnamed overlay over a risky element is unresolved and asks (6.3) |
| **Click inside an iframe** | Cross-origin frame content cannot be read | Unresolved: asks; the frame's origin is checked against blocked and allowed origins first (6.3) |
| **Layout shift between check and click** | An ad or a modal moves under the point | Re-resolve and compare identity right before the command (6.5); URL checked after; popups cleaned |
| **Drag-and-drop exfiltration** | Dragging text or a link into a field or drop zone on another origin, or onto a file drop zone | Both ends resolved; text into a field is typing with taint; a file drop zone is `upload` (always ask); cross-origin drag is `tainted`; end points outside the viewport refused (6.6) |
| **Key chords that act on the browser** | `Control+w` closes the user's tab, `F12` opens devtools, `Control+Shift+Delete` clears history | Chord table: browser shortcuts always ask, never granted, whatever Ardia does with them (section 10) |
| **Tab or window management reaching the user's tabs** | List, focus or close tabs and windows the user owns | The ownership rule of the Ardia spec (section 4) stays: only the gate's own tab ids are used silently. Any other id or window is `user_tab`: a card that shows title and address, always ask, never granted; closing the user's tab is a card of its own. Focus stealing is still undone by the existing guard (Ardia spec section 6 "Ardia never comes to the front") |
| **Clipboard** | Copy overwrites what the user copied; paste inserts a password from the clipboard | Copy and cut ask once per conversation; paste is judged as typing and asks on sensitive fields (section 10); the gate never returns clipboard content without a card |
| **`browser_route` rewrites traffic** | Routes outrank origin rules, can fulfil a blocked origin with chosen content, or add headers | Always ask with the full rule shown (pattern, action, body size, headers); `unroute` is run at conversation end and when the tab closes (the gate tracks the routes it created and lists them in the Browser tab); the origin check after every act still runs on the resulting address |
| **`browser_resize` and window moves** | Reshape the user's real window | Always ask, the card says which window and the size; applies to the Mono's own window only unless it is a `user_tab` action (then its own card) |
| **`eval` and `cdp`** | Arbitrary code in the page or the browser | Always ask, never granted, verbatim script on the card with a hash; fixed gate scripts stay separate |
| **Unknown command with a harmful meaning** | `ardia browse something-new` deletes data or opens a socket | Always ask at every level with the verbatim command; never granted; ReadOnly denies (section 8) |
| **Argument injection** | A value read as a flag or a second command | `--` after every value, `plain_value` and `literal_value`, a strict pattern for `command` (section 8) |
| **Blind clicking** | The Mono clicks coordinates it guessed | A read of the page since the last navigation is required (6.4) |
| **Cost and loops** | A Mono spams pointer actions or evals | The work budget and one-call-at-a-time rules stay (`gate.rs:75-78`); pointer actions count their two evals against it; a per-turn cap on `blind_pointer` cards (3) after which the gate refuses further ones until the user speaks |
| **Page text on a card** | A name that tries to look like an instruction on the card | Card labels pass `clean()` and quoting (`copy.rs`) as today; the verbatim command is rendered as code, not as prose |
| **Gate bug lets a new tool skip the classifier** | A tool without a class runs | The registry makes a class mandatory (section 9), the generic tool routes known commands to the typed path (section 8), and the tests of section 16 enforce both |

## 14. Approval card

The cards keep the existing shape (`copy.rs`, `trust/approval.rs`, desktop, web and phone) and gain
action kinds in `ActionDesc` (`copy.rs:78`):

- **`PointClick`**: "click at (412, 318) on {site}: {role} {name}", and under it the resolved
  element: tag, role, name, text, link address (host and path) or form action, whether it is
  covered. For an unresolved point: "zptah could not tell what is at (412, 318): {why}" with the
  frame origin when there is one. A thumbnail of the page with the point marked is phase 2 and only
  if the screenshot is already taken (no new Ardia call for the card).
- **`Drag`**: both ends in the same form, with an arrow.
- **`Chord`**: "press {chord}" and, for a browser shortcut, "this may be handled by Ardia itself:
  {what it would do}".
- **`Power`**, **`Route`**, **`Resize`**: the verbatim parameters (the script, the rule, the
  size), each with its own plain sentence of what it can do.
- **`UserTab`**: the tab's title and address, and the operation.
- **`UnknownCommand`**: the verbatim command line, each argument on its own line, and "zptah does
  not know this command".

Cards for always-ask calls show **no** "allow for this conversation" and **no** "do not ask again".
The existing wording rules apply (English and Vietnamese strings, `Lang::En` and `Lang::Vi`, no
em dash).

## 15. Failure modes

- **Ardia slow or gone.** The existing rules hold: a call that failed because Ardia went away is
  repeated only if it is a read (`may_repeat`, `upstream.rs:136`, which becomes "class is read or
  navigate"); every pointer, chord, power, user and unknown command is **never repeated**, and a
  command sent whose outcome is unknown says so ("the result of this action is unknown ... NOT
  repeated", `AU/act.rs` `run_act`). The resolve scripts are reads and may be repeated once.
- **Resolve fails or times out.** `eval` unavailable (the fake page has a `focus_fails` case),
  a timeout or an unparsable reply: the point is unresolved and asks (6.4). The gate does not skip
  the check to keep going.
- **Element changes between classify and click.** Re-check (6.5): the call fails, nothing is sent,
  the Mono is told to take a new snapshot.
- **Card waits for minutes.** The page may have changed: the same re-check runs after the card
  (as `after_card` does for refs, `AU/act.rs:594`).
- **Ardia lacks a command.** Exit 1 with `code: "unknown_command"` (Ardia spec 12b): the gate tells
  the Mono "this Ardia version does not have `<command>`; update Ardia" and audits it. It does not
  retry with another command.
- **A command opens a window or a popup.** The existing watch before and after (`AU/popups.rs`) runs
  for every pointer, chord and unknown command that can open one.
- **Stop.** Kills the in-flight `ardia` process as today (Ardia spec section 9), including the
  resolve scripts and a drag in progress. A drag interrupted between `down` and `up` is finished by
  the gate with an `up` at the source (cleanup), so a button is never left pressed.
- **Budget spent.** No command starts; "NOT started" as today (`budget.rs`).
- **The registry and Ardia drift.** Section 8 (discovery) warns; unknown commands still ask.

## 16. Tests

CI runs on Linux and Windows and has no Ardia, so nothing needs a real one (Ardia spec 12a). No
test depends on timing, on macOS, on Keychain, WKWebView or Metal (`CLAUDE.md`: keep tests
Linux-portable).

- **Fixtures** in `BD/ardia/fixtures/`, recorded from a real Ardia in phase 0 and checked in:
  `mouse_click.json`, `mouse_move.json`, `drag.json`, `point_resolve_link.json`,
  `point_resolve_button.json`, `point_resolve_covered.json`, `point_resolve_iframe.json`,
  `point_resolve_canvas.json`, `clickable_candidates.json`, `command_unknown.json` (exit 1,
  `code: "unknown_command"`), `dialog_*.json`, `route_*.json`, `tabs_user_list.json`. Until phase
  0 records them, the fixtures are hand-written from the section 3 shapes and marked as such in a
  `README` line of the fixture folder, and replaced when recorded.
- **Fake page** (`fake_page.rs`): elements get a rect, a `z` order and an optional frame; the fake
  answers `POINT_SCRIPT` and `CLICKABLE_SCRIPT` from them (the script text is fixed, the test
  asserts the exact text like `FOCUS_SCRIPT`), and answers `mouse` at the point by acting on the
  top element. A **scripted sequence** lets a test return a different element on the second resolve
  (the layout shift), so the TOCTOU re-check is tested by order of calls, not by time.
- **Class table** (table-driven, pure): for every tool of the registry and each of the three
  levels, assert allow, ask or deny against section 5. A test fails if a tool has no class, if a
  tool is offered at a level the table denies, or if an `unknown` or `power` or `user_tab` call is
  ever answered by the level (`answers_itself` false, `never_granted` true).
- **Pointer**: resolved link, button, submit, password field and bank-site button classify as their
  `ref` equivalents (compare the `Evaluation` of a ref click and a point click on the same fake
  element: equal); covered element asks; cross-origin frame asks and checks the frame origin;
  outside the viewport refused; blind click (no read since navigation) refused; re-check mismatch
  sends nothing; Stop during a drag sends the `up`.
- **Drag**: text into a field is typing (taint); file drop zone is upload; cross-origin is
  `tainted`; end outside the viewport refused.
- **Chords**: a pure table test for every row of section 10 and for every modifier combination not
  in a row (unknown chord asks), including paste and the Windows and macOS spellings (`Meta` and
  `Control`).
- **Snapshot**: candidates get `g` refs; an element inside a ref'd element does not; labels are
  fenced and scanned; a `g` ref after navigation fails with the "changed" text; a failing script
  returns the plain snapshot with the note; a click on a `g` ref goes through the pointer path.
- **Unknown command**: asks at Act and Full auto with the verbatim argv; denied at ReadOnly; never
  granted; a known command sent through `browser_command` is classified as its typed tool; a
  `command` that does not match the pattern is refused; arguments that start with `-` are refused.
- **Always-ask at Full auto**: `browser_route`, `browser_unroute`, `browser_resize`, eval, cdp,
  user-tab and user-data calls ask at Full auto (the regression of "Full auto still asks").
- **Updates to existing tests that assert the old behavior**: `BD/tests.rs:157-197,252-253` (the
  disabled-tools lists), `gate/tests.rs:22,176,314`, `ardia/tests.rs:1689-1808` (tool counts,
  `mcp__zptah_browser__browser_route`). A test that still passes only because it asserts the old
  "never available" text is a failure, not coverage.
- **Shell**: `shell.rs` tests stay unchanged.
- **Verification** follows `CLAUDE.md`: `cargo fmt`, `cargo nclippy -p monocode-core`, only the
  related tests, once, in one pass. The macOS-only parts (quit, launch) are not touched.

## 17. Phased plan

Each phase is releasable, adds to the registry only, and keeps the previous behavior working.

- **Phase 0, spike (no product code).** On a machine with Ardia: record the output of `ardia browse
  --help` or any command listing, `mouse`, `drag`, the dialog, network, storage and cookie
  commands, and `hover` at a point; measure whether `press` reaches the browser's shortcuts, whether
  clipboard is shared with the OS, whether `snapshot` has a cursor-interactive option, the coordinate
  space (CSS pixels or device pixels, relative to the viewport or the window), and which
  `ardia call` methods touch history, bookmarks and downloads. Replace the hand-written fixtures.
- **Phase 1, unblock the trigger case.** (a) `CLICKABLE_SCRIPT`, the `g` refs in `browser_snapshot`
  and `browser_click` on them (section 7); (b) `POINT_SCRIPT`, `browser_mouse` (`move`, `click`,
  `double_click`, `right_click`), `browser_hover` with `x,y`, `browser_drag`, the resolve, the
  re-check, the cards `PointClick` and `Drag`, the audit fields, the `blind_pointer` category,
  the blind-click guard; (c) the registry module with the existing tools moved in (no behavior
  change) so the class table test exists from the start. Not in phase 1: chords beyond today's,
  `browser_command`, the always-ask tools.
- **Phase 2, the rest of the everyday commands.** `browser_command` and `unknown_command`;
  the chord table and clipboard rules; `browser_keyboard`, `browser_get`, `browser_find`,
  `browser_wait`, `browser_dialog`, `mouse` `down`, `up` and `wheel`; own-tab management;
  the command discovery warning if Ardia has a listing.
- **Phase 3, the powerful and the personal.** `browser_route`, `browser_unroute`, `browser_resize`
  and `browser_window` as always-ask (the three move out of `ALWAYS_BLOCKED_TOOLS`, which is
  deleted); `browser_eval`, `browser_cdp`, storage and cookies; user tabs and windows; history,
  bookmarks and downloads; route cleanup at conversation end; the Browser tab's list of active
  routes.
- **Phase 4, copy and docs.** Prompt and soul rules (section 12), `FULL_AUTO_WARNING` and level
  explanations, `gate.rs` module header, the Ardia spec's section 5 "Not exposed" paragraph (a
  pointer to this spec), the Browser tab text, `docs/browser/` if it exists.

Settings: none new. Every new tool follows the Mono's existing level and origin lists.

## 18. Open decisions for the owner

1. **Blind pointer at Full auto.** This spec makes an unresolved point ask at Full auto too, with a
   per-frame grant (6.4). The alternative is to let Full auto click blind. The cost of the first is
   cards on canvas apps; the cost of the second is that the gate has no signal at all.
2. **Copy, cut and paste** (section 10): ask once per conversation for a copy, or never ask for
   copy and cut because the clipboard is not a secret? Depends on whether Ardia shares the OS
   clipboard.
3. **Closing a user's tab.** This spec makes it an always-ask card. Should it be refused instead,
   since the only safe outcome of a card here is "no"?
4. **`browser_route` grants.** Always ask every time, or allow a conversation grant for an
   identical rule? This spec says every time.
5. **`user_data` reads.** The one grant allowed (bookmarks and history titles) is a convenience;
   cut it if the owner prefers one rule for the whole class.
6. **Candidate limit and labels** for `g` refs (80, 80 characters): numbers chosen for cost, to be
   tuned on real pages in phase 1.

## 19. Commands to confirm

The sandbox that wrote this spec had no Ardia and did not run it. Everything below is **not**
established by the repository and must be confirmed with the owner (or by the phase 0 spike on a
machine with Ardia) before the phase that needs it. The design does not depend on any single
answer, because an unknown command asks (section 8).

1. **The complete command list of `ardia browse` and of `ardia call`**, and whether Ardia can print
   it (a `--help` form or a method), so the registry can be tested against it and the Browser tab
   can warn about commands zptah lacks.
2. **`ardia browse mouse`**: sub-commands (move, click, down, up, wheel, double click, right click),
   arguments, the **coordinate space** (CSS pixels of the viewport, device pixels, or the window),
   whether `click at x,y` is one command or move then click, how modifiers are given.
3. **Drag**: the command name and shape, whether it takes two points, refs or both, and whether it
   can drag across frames or out of the page.
4. **`hover`** with coordinates, and `dblclick`, right click and middle click for refs (only
   `dblclick` appears in the repo, as a flow step verb, `AU/flow_model.rs:426`).
5. **`press` and `keyboard`**: whether a chord goes to the page only or to the browser's own
   shortcuts (close tab, new tab, devtools); the syntax of modifiers on each platform; whether
   `keyboard type` with a newline presses Enter (the repo says it did not submit on 0.7.0, Ardia
   spec line 641).
6. **Clipboard**: whether Ardia has clipboard commands and whether the page's clipboard is the
   OS clipboard.
7. **Network routing** (`route`, `unroute`): command names and the rule format (pattern, abort,
   fulfil, headers), and whether a route lives past the session.
8. **Window commands** (resize, move, focus, minimize, new window, profile switch beyond
   `windows.switchProfile`), and whether any works on a background window without taking focus.
9. **Dialogs** (alert, confirm, prompt, beforeunload): the command and whether an unhandled dialog
   blocks the tab.
10. **Storage and cookies**: read and write commands, and whether HttpOnly cookies are readable.
11. **`eval` without `--isolated`** and `cdp` with arbitrary methods: any restrictions of Ardia
    itself, and the `batch`, `pushstate`, `js`, `script`, `addinitscript` and `removeinitscript`
    names in `AU/flow_model.rs:452-453` (are they real commands or only names the flow check
    guards against).
12. **Snapshot**: whether there is an option for cursor-interactive or clickable elements, and
    whether it gives them `eN` refs.
13. **`ardia call` methods for history, bookmarks, downloads and `tabs.input`**: names, shapes, and
    whether `tabs.input` (named in Ardia spec line 21) sends input events that could replace
    `mouse`.
14. **Downloads**: whether a click that starts a download needs its own command, and where the
    file goes (the Full auto text says downloading runs without asking, `trust.rs:114`; there is no
    download tool today).
15. **Error codes** for a missing command (`unknown_command` is the only one seen) and for a
    point outside the page.
16. **Linux and Windows**: any of the above that differs on those platforms (the Ardia spec
    section 1, decision 4, assumes the same CLI; Ardia's platform flags turn off some extras).
