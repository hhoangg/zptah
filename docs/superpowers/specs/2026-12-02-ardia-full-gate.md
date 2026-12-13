# Mono Browser: every Ardia command through the gate - design

Status: design spec (revision 2, after review and owner decisions O1 to O5). No code. Date:
2026-12-02. Native app only.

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
Ardia's power. Trigger: a Mono could not click a `div` with a background image (no `ref` in the
snapshot) and could not use `ardia browse mouse` because the gate does not expose it and the shell is
denied.

The other layer is the one that exists: the gate. It stays the only path to Ardia. What changes:

1. **Every Ardia command is a gate tool**, typed, and every tool has a **class** (section 4). The
   class decides what the gate checks, at which trust level the call runs and when it asks.
2. **Coordinates are resolved before they are classified**, in a coordinate system the gate
   calibrates at run time and fails closed on (section 6).
3. **Nothing is "unavailable" for being powerful.** `browser_route`, `browser_unroute` and
   `browser_resize` become "always ask" with their own card text; Full auto still asks the first
   time. Closing the user's own tab is a card, not a refusal (O2).
4. **A command the gate does not know** becomes an ask card with the verbatim command, never a
   silent refusal and never auto-approved at any level. Before it runs, every address in it passes
   the origin rules, which refuse and do not ask (section 8).
5. **The snapshot gets refs for clickable elements without a role** (section 7).
6. **"Always allow in this session"** (O1, section 5.1): the always-ask cards of the narrowest,
   safest tools carry a checkbox that stops the repeated questions for that exact thing, in memory,
   for that session only.
7. **The shell deny rule stays** as a guard against going around the gate and costs no capability
   (section 12), with two honest limits (section 8.5).

The value of the gate is unchanged: site classifier (bank, payment, sensitive sites), origin rules,
taint and prompt-injection tracking, approval cards, grants, audit and Stop. A raw shell `ardia`
would skip all of it.

### What this spec cannot settle

The sandbox that wrote this spec has no Ardia, and `ardia` was not run. The official command list is
not available, so section 3 lists only what the repository proves and marks the rest. `ardia browse
mouse`, `drag` and key-chord semantics are known from the owner's words only (`grep` for `browse
mouse`, `elementFromPoint` and `drag` finds nothing in `BD` or the specs). The design survives that
gap in three ways: unknown commands ask (section 8), coordinate actions check themselves at run time
on the owner's machine (section 6.0 and 6.1), and chords are classified by what they would do if the
browser handled them (section 10). Section 19 lists what to confirm; two answers (items 2 and 3, the
mouse and drag syntax and the coordinate system) were first written as preconditions to merging phase 1.
Owner decision 2026-12-02: phase 1 merges first, fail closed, and the syntax and coordinate system are
verified with real Ardia in a local session before any release (section 17).

## 2. Current state (verified on main)

- **The tool set is fixed.** `TOOLS` is 14 read tools and `ACT_TOOLS` is 10 act tools
  (`BD/ardia/upstream.rs:68-97`); the MCP definitions are at `upstream.rs:1619-1660`. Each act tool
  takes a snapshot `ref` (`AU/act.rs:117-229`, `build_plan`), never coordinates. Dispatch of a call
  to its handler is in `upstream.rs` (`call_tool`, the `"browser_tabs" => self.tabs(...)` arm at
  `:619`); `may_repeat` (`:136`) lets only `TOOLS` repeat.
- **Some tools never run.** `ALWAYS_BLOCKED_TOOLS = ["browser_route", "browser_unroute",
  "browser_resize"]` (`B:40`). `Policy::evaluate` denies them first (`BD/gate.rs:219-221`) and
  `disabled_tools_ardia_for` lists them for the harness at every level (`BD/trust.rs:149-152`). The
  stated reasons are that routes outrank origin rules and a resize reshapes the user's real window
  (`B:36-39`).
- **ReadOnly turns the act tools off, and not `browser_tabs`.** `Policy::evaluate` denies
  `ACT_TOOLS`, the approval tool and `browser_tabs adopt_active` at ReadOnly (`gate.rs:230-236`).
  `browser_tabs` is in `TOOLS`, so `list`, `new`, `select` and `close` of the gate's own tabs run at
  ReadOnly today; only `adopt_active` is denied.
- **`browser_upload` is conditional** (`gate.rs:226-228`, `B:68-71`, `AU/uploads.rs:26`). Unknown
  tool names are refused by name: "is not an available browser tool" (`gate.rs:223-225`).
- **The shell is closed by a guard, not a boundary.** `SHELL_DENY = "Bash(ardia:*)"` (`B:34`) is
  added to Claude's disallowed list (`B:521`). A Codex Mono declines approval requests for it and,
  in every access mode, interrupts a turn that starts one (Codex announces a command before it asks):
  the decline is the real block, and in full access the interrupt is best effort, the command may
  complete first
  (`provider.rs`, `codex_stops_ardia`). `BD/ardia/shell.rs:1-4,37`
  flags a shell command that runs `ardia` in the audit.
- **What the gate checks per act:** a fresh scoped read (`AU/act.rs:491-560`, `act_tool`;
  `AU/fresh.rs`), the shared classifier (`BD/risk/`, `TrustState::evaluate`), origin rules before
  and after (`gate/origins.rs`), taint and injection (`defense.rs`, `AU/act.rs:304-318`), cards
  (`trust/approval.rs`, `copy.rs`), conversation grants (`trust/grants.rs`), audit rows
  (`trust/audit.rs:67-121`) and the cleanup of stray windows (`AU/popups.rs:201-214`).
- **`Tier::Always` is used on the Ardia path** and is what "always ask" means today. `tier_of`
  (`trust.rs:207-238`) returns it for `browser_file_upload` and the approval tool; the Ardia code
  builds it by hand for taking over the user's tab (`AU/act.rs:1431`) and for `flow_save`
  (`AU/flow.rs:1329`); `ask_card` passes it to the card (`AU/act.rs:888`). Its effects are exactly
  three: `TrustState::evaluate` ignores every grant for it (`trust.rs:689`), `commit` records no
  grant for it (`trust.rs:731`), and `offers_conversation(categories, always_asks_tool)` hides the
  "allow in this conversation" button (`trust/approval.rs:460-466`).
- **A level can still answer an always-ask card today.** `BrowserLevel::answers_itself`
  (`trust.rs:127-135`) looks only at the categories, `site_kind` and `TabTransfer`, not at the tier;
  its single caller is `ask_card` (`AU/act.rs:875`). Full auto's categories are `full_auto_asks`
  (`BD/risk/decide.rs:68-79`).
- **Grants.** `GrantBook::grant(site, categories)` keys by registrable site only, drops
  `never_granted` categories (`BD/risk/decide.rs:50-60`) and, with a store, saves to the database
  per Mono and conversation (`trust/grants.rs:83-115`). They are conversation-long and persisted,
  not in-memory.
- **Refs.** `snapshot` shows role and name only; an element with no role has none (Ardia spec
  12b). An act runs only on refs from a snapshot the Mono took (`NEVER_SEEN`).
- **The gate already sends fixed scripts** with `eval --isolated` (`AU/focus.rs:16`,
  `FOCUS_SCRIPT`), parses the page-controlled reply strictly and never shows it to the Mono. The
  fake page panics on an `eval` that is not `--isolated` or not that script
  (`BD/ardia/fake_page.rs:205-215`).

## 3. Ardia commands known from the repository

Sources: the Ardia spec (sections 1, 5, 12b), the gate code and the recorded fixtures in
`BD/ardia/fixtures/`. **This is not Ardia's full list.** The official list was not available. Every
row without a citation is "to confirm" and is repeated in section 19.

`ardia browse` (agent-browser's command set, Ardia spec line 17), always as
`ardia browse --session S --json <cmd> [flags] -- <values>` (Ardia spec line 596):

| Command | Seen in | Today |
|---|---|---|
| `open`, `back`, `forward`, `reload` | `AU/flow_model.rs:432-449`, fixtures `browse_open`, `browse_back`, `browse_forward`, `browse_reload` | tools (read tier) |
| `snapshot [-i] [-s css]` | `AU/read.rs:371,571`, fixtures `browse_snapshot*` | tool |
| `read`, `get text`, `get url`, `get title`, `get attr`, `get count` | Ardia spec 5, 12b; fixtures `get_attr_*`, `browse_get_*` | `browser_read`, internal |
| `screenshot`, `console`, `errors`, `scroll` | fixtures `browse_screenshot`, `browse_console`, `browse_errors`, `browse_scroll` | tools |
| `click`, `check`, `uncheck`, `hover`, `fill`, `type`, `select`, `press`, `upload` | `AU/act.rs:117-229` | tools (ref only) |
| `dblclick` | `AU/flow_model.rs:426,437` (a flow step verb) | not exposed |
| `find <by> <value> <verb> ...` | `AU/flow_model.rs:277,302,436,891` | not exposed |
| `keyboard type <text>` | Ardia spec line 641; `AU/flow_model.rs:905-915` | not exposed |
| `wait` | `AU/flow_model.rs:445`; Ardia spec 12b | not exposed |
| `form` | Ardia spec 12b; fixture `browse_form_login` | internal |
| `eval [--isolated] -- <script>` | `AU/read.rs:218`, `AU/focus.rs` | internal, fixed scripts only |
| `cdp [--target T] [--param p] -- <Method>` | `AU/act.rs:1710`, `AU/popups.rs:160,351` | internal, fixed methods only |
| `tab list`, `tab <id>`, `tab new`, `tab close`, `window new`, `read <url>`, `read-urls`, `click --new-tab` | Ardia spec 12b "Tabs and profiles" | `tab list` and `tab <id>` internal; the rest are never sent (they open tabs in the wrong profile) |
| `flow list/show/run/save/steps` | Ardia spec 7, 12b; fixtures `flow_*` | `flow_*` tools |
| `fill-otp` | `AU/flow_model.rs:448` | never (blocked by design) |
| `batch`, `pushstate`, `js`, `script`, `addinitscript`, `removeinitscript` | `AU/flow_model.rs:452-453` | not exposed |
| `mouse`, `drag` | **owner's words only**, nowhere in the repository | to confirm |
| network routing, storage, cookies | "not exposed" in Ardia spec line 227; command names not in the repo | to confirm |
| dialogs | not in the repo (`dialog` is only an ARIA role, `AU/page.rs:171`) | to confirm |

**Aliases the repository already knows.** The flow check accepts these head words and maps them to
a step kind (`AU/flow_model.rs:404-455`, `kind_of`, case-insensitive):

| Alias | Means | Class |
|---|---|---|
| `goto`, `navigate`, `visit` | `open` | navigate |
| `key` | `press` | chord |
| `evaluate`, `js`, `script` | `eval` | power |
| `snap` | `snapshot` | read |
| `refresh` | `reload` | navigate |
| `scrollintoview`, `scrollinto` | `scroll` | read |
| `text` | `get text` | read |
| `dblclick` | `click` (double) | act or pointer |
| `uncheck` | `check` (off) | act |
| `addinitscript`, `removeinitscript`, `cdp`, `batch`, `pushstate` | script kinds | power |

Whether the CLI itself accepts each alias (or accepts abbreviations or other capitalizations) is not
known from the repo (section 19, item 17). The registry of section 9 holds this table so the gate
treats an alias as the command it means.

`ardia call <method>` (control socket, protocol 4): `hello`, `profiles.list`, `windows`,
`windows.switchProfile`, `tabs.list`, `tabs.hold`, `tabs.release`, `settings.get`
(`BD/ardia/controller.rs:901,1152`, fixtures `hello`, `profiles`, `windows*`, `tabs_*`). The Ardia
spec also names `tabs.input`, `tabs.diagnostics`, history, bookmarks, downloads and `apply` (lines
20-22, 185) without shapes, and the Ardia skill text in the harness names userscripts, config, themes,
hooks and site notes as things `ardia call` reaches; the repo does not show their methods. `ardia
tabs open|close` (`runner.rs:600-615`) and `ardia events` (`controller.rs:713`) are used internally.

Exit and error codes (Ardia spec 12b): 0 ok, 1 refused or failed, 2 unreachable; codes include
`unknown_command`, `unknown_ref`, `stale_ref`, `vocab_superseded`, `not_visible`, `tab_asleep`. The
code `unknown_command` is how the gate learns that an Ardia build lacks a command (section 15).

## 4. Command classes

Every gate tool belongs to exactly one class, held as data in one registry (section 9).

| Class | Id | What it is | Examples |
|---|---|---|---|
| Read | `read` | Reads or moves the view; changes no page state | snapshot, read, get, screenshot, console, errors, scroll, wait, find (locate only), flow list/show |
| Navigate | `navigate` | Loads an address in the session's own tab | open, navigate, back, forward, reload |
| Act | `act` | Changes a page through an element the gate can name | click, type, fill, select, check, hover (ref), press (with a ref or a read focus) |
| Pointer | `pointer` | Acts at coordinates | mouse click, move, down, up, wheel, double and right click, hover at x,y, drag |
| Key chord | `chord` | Keys with modifiers, and keys that are not typing | `Control+a`, `Meta+w`, `F12` |
| File | `file` | Moves files | upload, download, flow save |
| Own tabs | `own_tab` | Tab actions on tabs the gate opened | list, new, select, close, bind |
| User tabs | `user_tab` | Anything that reaches a tab or window the user owns | adopt, list all tabs, focus, close, move, resize the user's window |
| Power | `power` | Runs code or changes the browser's behavior | eval, cdp, network route and unroute, storage and cookies, init scripts, devtools, window resize |
| User data | `user_data` | Ardia's data of the user | history, bookmarks, downloads list, profiles |
| Ardia admin | `ardia_admin` | Ardia's own configuration, which outlives the conversation | settings, `apply`, `tabs.input`, userscripts, hooks, config, themes, site notes |
| Flow | `flow` | Replays recorded steps | flow run (Ardia spec section 7) |
| Unknown | `unknown` | A `browse` command not in the registry | anything Ardia adds later |

`read`, `navigate`, `act`, `file` (upload) and `flow` keep their current policy exactly (Ardia spec
sections 5 to 7); only the tool list grows inside them. New policy is for `pointer`, `chord`,
`own_tab`, `user_tab`, `power`, `user_data`, `ardia_admin` and `unknown`.

## 5. Trust levels per class

"Ask" means an approval card through the existing queue (`trust/approval.rs`). "Risk" means the
shared classifier decides: it asks for the reasons of Ardia spec section 6 and otherwise runs.
"Deny" means the gate refuses with a tool error that names the level that would allow it.
"Always ask" means `Tier::Always`: no conversation grant ever covers it and no level answers it. The
column "Session box" says whether the card carries "Always allow in this session" (section 5.1).

| Class | ReadOnly | Act | Full auto | Session box |
|---|---|---|---|---|
| `read`, `navigate` | run | run | run | no |
| `act` | deny | risk | risk, risky steps approved by the level (as today) | no |
| `pointer`, resolved | deny | risk on the resolved element | risk (as `act`) | no |
| `pointer`, unresolved (`blind_pointer`) | deny | ask | ask | yes, keyed by frame (5.1) |
| `chord` | deny | by the chord table (section 10) | same table | zoom, copy and cut only |
| `file` (upload, flow save) | deny | always ask | always ask | no |
| `own_tab` (list, new, select, close of the gate's own tabs) | **as today: run** | run | run | no |
| `user_tab` (including closing the user's own tab, O2) | deny | always ask | always ask | no |
| `power`: `browser_route`, `browser_unroute`, `browser_resize` | deny | always ask | always ask | yes, exact rule or size |
| `power`: eval, cdp, storage and cookies, init scripts, devtools | deny | always ask | always ask | no |
| `user_data` | deny | always ask | always ask | no (O5: no grant at all) |
| `ardia_admin` | deny | always ask | always ask | no |
| `flow` | deny | as today | as today | no |
| `reserved` (8.2: cookies, storage, route, unroute, network, clipboard, download, eval, addinitscript and their aliases, from phase 2) | deny | always ask, or "a dedicated tool comes in a later phase" while 8.2 (b) applies | same | no |
| `unknown` (`browse` only, never a reserved name) | deny | always ask | always ask | yes from phase 3, exact argv, only when the first run returned no page data (5.1) |

Rules behind the table:

- **ReadOnly never gains power.** Anything that can change something is denied at ReadOnly, as the
  act tools are today (`gate.rs:230-236`). An unknown command is denied there too, since the gate
  cannot know it only reads. `own_tab` keeps today's behavior (`list`, `new`, `select`, `close` of the
  gate's own tabs run at ReadOnly; `adopt_active` is denied); this spec does not change it.
- **Always ask is `Tier::Always`, and the level must honor it.** Today a level can answer a card
  whose tier is `Always` (see section 2: `answers_itself` ignores the tier). This spec requires
  `answers_itself` to take the evaluation's tier and return false when it is `Tier::Always`
  (defense in depth, with a test for every `Tier::Always` evaluation the Ardia path can build:
  upload, flow save, tab takeover, and every new always-ask tool, at all three levels). This also
  makes `browser_upload` and `flow_save` ask at Full auto, which is what the Ardia spec already
  says (section 6, "Uploads"); the Full auto copy at `trust.rs:114` says uploads run unasked, so that
  copy must be fixed in the same change (open decision 6).
- **Categories.** Four new categories give cards and audit rows a reason: `power_tool`,
  `user_browser` (user tabs, user windows, user data, a chord that acts on the browser itself),
  `unknown_command` and `blind_pointer`; `ardia_admin` rows use `power_tool`. `Category::parse` and
  its `ALL` array grow from 15 to 19 (`risk.rs:48`); old rows keep reading. Exactly these are
  added to `full_auto_asks` (`risk/decide.rs:68`) **and** to `never_granted` (`risk/decide.rs:50`).
  "Never granted" means: the persistent, per-site conversation `GrantBook` can never hold them, and
  `offers_conversation` never offers the old "allow in this conversation" button for them. This is
  not in conflict with the session box: session grants are a separate in-memory mechanism with its
  own key (5.1), and the one grant of the draft that was keyed by frame (`blind_pointer`) lives
  there, not in the `GrantBook` (whose `grant(site, categories)` has no frame in its key,
  `trust/grants.rs:83`).
- **The Mono's own `declared_risk` still only adds questions** (`upstream.rs:1625`).
- **`FULL_AUTO_WARNING` and `explanation()`** (`trust.rs:110-119`) are updated to name the new
  always-ask reasons.

### 5.1 "Always allow in this session" (owner decision O1)

> **Status (2026-12-09): not built.** The phase 1 code (`trust/session_grants.rs`) was removed:
> no card ever offered the box, because the run origin of condition 4 was never wired. Every
> card offers only Allow once, Allow in this conversation (where allowed) and Don't allow. Build
> this section again from scratch together with the run origin.

Some always-ask tools get asked many times in a row (several resizes to the same size, the same
route, the same unknown command, clicks inside one canvas). The card of those tools carries a
checkbox "Always allow in this session". It is narrow, in memory and short-lived.

**Where it lives.** A new `SessionGrants` set inside `TrustState` (`trust.rs`), memory only. It is
never written to the store (unlike `GrantBook::grant`, which saves to the database,
`grants.rs:96-110`), never shared between conversations, and cleared in `end_conversation`
(`trust.rs:751`), by Stop and by the take-back of a site (`TrustState::take_back`). "Session" means
the app session the gate already keys everything by (`id` in `act_tool`, `end_conversation_everywhere`
in `gate.rs`). The Browser tab lists the live session grants with Revoke.

**The key.** `SessionKey { class: SessionClass, site: String, scope: String }` where `site` is the
registrable domain of the tab (empty for `resize` and for `route`, whose effect is not tied to the
tab's site), and `scope` is canonical per class:

| Tool | `scope` | So the grant covers |
|---|---|---|
| `browser_resize` | `<width>x<height>` of the Mono's own window | that exact size, nothing else |
| `browser_route` | `<url pattern>` + `<action>` + hash of body and headers; **no site** (empty `site`, see "Route grants" below) | that exact rule, same URL pattern and action; a changed body or header is another rule |
| `browser_unroute` | the pattern, and only of a route this session created | removing a route the gate itself saw created |
| unknown `browse` command (phase 3, non-reserved only) | the verbatim argv: `command` and every argument, in order | that exact command line on that site, byte for byte |
| `blind_pointer` | `<frame origin>` + `<kind: iframe, canvas or shadow>` | clicks and drags in that frame or canvas of that site (not by coordinates) |
| zoom chords, copy and cut | the normalized chord | that chord |

**When the box is offered** (`offers_session`, next to `offers_conversation`, same card plumbing:
`Request.offer_session`). All of these must hold when the card is built:

1. the tool's class is in the "yes" cells of the table above;
2. the evaluation has none of: `injection`, `tainted`, `payment`, `credential_entry`,
   `account_security`, `soul_rule`, `sensitive_site`, and `site_kind` is none (never on a banking or
   payment site);
3. no injection was detected in the run, and the run has no **foreign read**. `TrustState` tracks the
   injection flag today (`injection`, `flag_injection`, `injection_flagged`, `trust.rs:492` on
   `main`). It does **not** track "taint" as a flag: taint is a per-evaluate category, decided when
   an action is evaluated by `carries_read_data` (`trust.rs:523`) against `read_tokens`
   (`trust.rs:392`), which `note_read` (`trust.rs:502`) fills with the words of every page read and
   the domain each came from. So this spec defines the condition from what exists: a **foreign read**
   is a `read_tokens` entry whose domain differs from the tab's registrable domain. New
   `TrustState::has_foreign_reads(site)` returns whether any such entry exists. It is computed when
   the card is built and again when a grant is used (never cached), and it resets with `read_tokens`
   in `begin_run` (`trust.rs:431`) and `end_conversation` (`trust.rs:761`);
4. the turn is the user's own: the run was started by the local user's message, with no content
   from another member or a remote sender in it. `begin_run_trust(session, message)`
   (`AU/act.rs:300`) gets only the text today, and `begin_run` (`trust.rs:431`) treats an empty
   message as "not typed by the user" (an automation or another Mono), which is the only run-origin
   signal that exists. The run's origin (`RunOrigin::Local` or `Relayed`) is new plumbing the
   implementation must add where the run starts; until it exists the box is not offered (fail
   closed). An empty message already counts as not the user's own;
5. for an unknown command (phase 3), the first run of that exact command returned **no page data**
   (an empty or status-only reply, so nothing was read); a command whose reply carried page data is
   never offered the box, because its repeats could carry data out or in.

**Route grants.** The `browser_route` key is the exact rule only (pattern, action, hash of body and
headers) with **no site**. A tab-site condition would be meaningless: a route applies for the whole
session and can fulfil or abort requests to any origin, so "the tab's site is not sensitive" says
nothing about what the rule touches (section 13: routes outrank origin rules). In place of
condition 2's `sensitive_site` and `site_kind` tests for this tool, the gate glob-matches the rule's
URL pattern against three lists before the card; a wildcard counts as possibly matching:

- the Mono's **blocked origins**: a pattern that matches one is **refused with a tool error and no
  card**, as for `browser_navigate`;
- the Mono's **allowed list**, when it has one: a pattern that can match an origin outside it is
  **refused with no card**;
- the **sensitive-site table** (bank, payment, sensitive sites): a pattern that matches one still
  **asks, but with no session box**.

The rest of conditions 2 to 4 (injection, foreign read, the user's own turn) apply as for every
tool. The same glob check runs again each time a grant is used.

**When it is honored.** The address check of 8.3 (`unsafe_address` and the blocked and allowed
origins) runs **before** the grant lookup, on every call, so a grant never skips it; grants are
looked up only after it passes, since a call that a grant answers shows no card and the check could
not be "before the card". At use time conditions 2 to 5 (and the route glob check) are checked again, because a run can
become tainted after the grant was made: a grant is ignored (the card is asked again, without the
box until the run is clean) while an injection is flagged or a foreign read exists. A hit is audited as
`SessionGrant` (new `AuditDecision`, tier letter `K`), and the first answer as `AskedAllowedSession`
(new). Neither reads as `FullAuto`.

**Full auto.** It asks the first time (these categories are in `full_auto_asks` and the tier is
`Always`), the user ticks the box, and the session grant then answers the repeats at Full auto as at
Act.

**Relation to the existing grants.** `GrantBook` and `Answer::AllowedTask` are untouched.
`commit` (`trust.rs:726-738`) gets one more arm for `Answer::AllowedSession` that writes only to
`SessionGrants`. The old button stays hidden for `Tier::Always` (`approval.rs:460-466`); the new box
is a different control with its own label that names the scope ("Always allow resizing to 1280 x 800
in this session").

**Excluded from the box, and why.** Each of these can move data out of the browser, persist beyond
the conversation, or touch what is the user's own, so a repeat must be a fresh human decision:

- `browser_eval`, `browser_cdp`, `addinitscript`: arbitrary code, and its result is data that can be
  carried out; an exact-script grant would still let the Mono run it on any page it navigates to.
- storage and cookie reads and writes: session tokens leave, or persistence is planted.
- anything on the user's own tabs and windows (`user_tab`, including closing the user's tab, O2),
  and `user_data` (history, bookmarks, downloads, profiles; O5): the user's own data.
- `ardia_admin` (settings, `apply`, `tabs.input`, userscripts, hooks, config): persists beyond the
  conversation and can run on every page, banks included.
- `upload`, `download`, `flow_save`: files move out, or a shared store changes.
- chords that act on the browser itself (close, new tab or window, quit, devtools, view source,
  clear data): they destroy or expose the user's state.
- reserved commands (8.2: cookies, storage, route through `browser_command`, clipboard, download,
  eval and the rest): never offered the box through `browser_command`, even before their typed tool
  exists.
- unknown `call` methods: not reachable at all (section 8).
- any call on a sensitive site, and any call in a run with injection or taint.

## 6. Coordinate actions

New tools (section 9): `browser_mouse` (`move`, `click`, `double_click`, `right_click`, `down`, `up`,
`wheel` at `x,y`), `browser_hover` with `x,y` as an alternative to `ref`, and `browser_drag`
(`from` and `to`, each a `ref`, a `g` ref or `x,y`). They run `ardia browse mouse` and the drag
command (names and arguments to confirm, section 19).

### 6.0 One coordinate system, converted by the gate, calibrated at run time

The page's `elementsFromPoint(x, y)` takes **CSS pixels in the layout viewport** (`clientX` and
`clientY`). `ardia browse mouse` may take device pixels or window coordinates, and a screenshot may
be scaled by `devicePixelRatio` or by browser zoom. If those were mixed, the gate would classify
element A and click element B. So:

- **Tool parameters are CSS pixels of the viewport, always.** The tool description says so and
  states the viewport size from the latest read of it. The gate, not the Mono, converts to whatever
  `mouse` takes, through a per-tab map `CoordMap { scale, offset_x, offset_y }`.
- **`POINT_SCRIPT` also returns** `devicePixelRatio`, `visualViewport.scale`,
  `visualViewport.offsetLeft` and `offsetTop`, `innerWidth` and `innerHeight`. The point is
  **unresolved** (section 6.4) when `visualViewport.scale != 1` (pinch zoom), the visual viewport
  offset is not 0, or `innerWidth` and `innerHeight` differ from the size recorded at the Mono's
  latest screenshot (the gate records it on every `browser_screenshot` and tells the Mono the CSS size
  in the reply). With no screenshot of this page since its last navigation or resize, the call is
  refused with "take a screenshot or snapshot first" (the blind-click guard, 6.4).
- **Zoom chords** (`Control+=`, `Control++`, `Control+-`, `Control+0` and their `Meta` forms) are
  always-ask chords (section 10), because they change `devicePixelRatio` and `innerWidth` under every
  coordinate the Mono holds.
- **Runtime calibration (hover match).** The sandbox that wrote this spec cannot run Ardia, so the
  coordinate mapping is not assumed: it is measured, on the user's machine, before the first
  coordinate action of each tab, and again whenever `devicePixelRatio`, `innerWidth` or `innerHeight`
  changes. It uses only gate-fixed scripts and the commands the feature already needs:
  1. a fixed script picks two to three **probe points** on plain, non-interactive **leaf** elements
     (no element children; not a, button, input, `[tabindex]`, `[onclick]` or `cursor: pointer`),
     each at most 120x120 CSS px and at most 2% of the viewport area, with distinct bounding boxes at
     least 40 CSS px apart. Hovering them changes no state of their own. This is not a promise that
     nothing happens: a `mouseover` or `mouseenter` handler delegated on a parent (a menu, a tooltip)
     still fires when a "non-interactive" element is hovered. The gate accepts that, because the
     alternative is no calibration at all. If the page has fewer than two such elements calibration
     cannot run and coordinate actions on this tab are refused ("this page has nothing to
     calibrate on");
  2. **a probe is rejected if a wrong mapping would also hit it.** For each candidate map the gate
     can try (identity, device pixels, window offset) it computes where the probe point would land
     under that map; if that landing point is inside the probe's own rect, the probe cannot tell the
     maps apart and is dropped (a wrong mapping must miss the probe). Fewer than two discriminating
     probes means calibration cannot run, same refusal as above;
  3. for each probe the gate converts the CSS point with the current `CoordMap` (first guess:
     identity), sends `mouse move`, then runs a fixed script that returns the identity of the deepest
     element matching `:hover` (`document.querySelectorAll(':hover')`, last item) and compares it
     with the element `elementsFromPoint` returned for the same CSS point. **The match must be exact:
     the deepest `:hover` element is the probe element itself, not a child and not a parent.**
     `elementsFromPoint` returns the deepest element that passed hit-testing, so with a correct
     mapping the two are the same node; accepting a child would let a wrong mapping land on a child
     (a "Delete" button inside a card `div` classified harmless) and still verify;
  4. if every probe matches, the map is accepted for this tab and these dimensions. If they differ,
     the gate tries the two candidate maps `device pixels` (scale by `devicePixelRatio`) and
     `window offset` (not derivable without the window chrome size, so only tried if the
     calibration script can read `screenX`, `outerHeight` minus `innerHeight`); if none matches,
     **coordinate actions are refused on this tab, fail closed**, with the reason in the tool error.
  The same check runs again on every action (6.5), so a calibration that was right once cannot make
  a later wrong click safe.
- **If hover does not move `:hover`** (Ardia sends no real mouse movement, or the page is
  backgrounded and does not update it), calibration fails and the feature is off for that tab, which
  is the safe result. Whether Ardia's background tabs update `:hover` is item 2 of section 19.
  Confirmed 2026-12-02 with Ardia 0.7.0: `:hover` does update after `mouse move` on a background
  session tab, and the coordinates are CSS pixels of the layout viewport (identity map, at
  `devicePixelRatio` 1, 2 and 3), so calibration picks identity. The other maps stay as the
  fail-closed fallback. Browser zoom (Ardia's `zoomIn` command) was NOT tested, because it acts on
  the user's own tab.

### 6.1 Resolve before classify

The gate asks the page what is at the point, the way `FOCUS_SCRIPT` asks what has the focus:

1. `x` and `y` are validated: finite numbers inside the viewport (never text). They are printed as
   numbers into a **fixed script** (`POINT_SCRIPT`); no other part of it comes from the Mono.
2. It runs with `eval --isolated` (never in the page's world, Ardia spec 12b) and uses
   `document.elementsFromPoint(x, y)`. It returns a JSON string with, for the top element and the
   nearest interactive ancestor: tag, `role`, `aria-label`, visible text (80 chars), `type`,
   `autocomplete`, `name`, resolved `href`, `target`, the form index and resolved `formAction` (and
   the submit button's text), `disabled`, `pointer-events`, `cursor`, the bounding rect, the values
   of 6.0, and flags: `iframe`, `shadow`, `canvas`, `covered` (the top element is not the interactive
   one) and `transform` (the element or an ancestor has a non-identity `transform`, `perspective`,
   `filter` or CSS `zoom`).
3. The reply is page-controlled text: parsed strictly, clipped, shown only as cleaned label text on
   the card. A reply that does not parse is "unresolved".
4. The result becomes `ElementSignals` through the same builder as a ref
   (`AU/fresh.rs:479`, `element_signals`) and the same path decides it (`AU/act.rs`, `evaluate` and
   `decide`): a link's `href` against the origin rules, a submit control's form `action`, a field's
   kind (password and one-time code stay blocked), a button's name against the risk lexicon. Nothing
   in the classifier is new: the point becomes the inputs it already takes.

`POINT_SCRIPT` and `CLICKABLE_SCRIPT` (section 7) are **fixed**, run `--isolated`, read only the DOM
and never give their result to the Mono; this is the precedent of `FOCUS_SCRIPT`. They are different
from the Mono's `browser_eval`, which is always-ask (section 9). The fake page's assert
(`fake_page.rs:205-215`) changes from "the only eval is `FOCUS_SCRIPT`" to "every eval is one of the
fixed gate scripts (`FOCUS_SCRIPT`, `POINT_SCRIPT`, `CLICKABLE_SCRIPT`, the calibration scripts)",
still a closed set, and a test asserts that closed set against the `const` list.

### 6.2 What counts as "can tell"

The gate can tell when the top element is a plain element (not a frame, not a shadow host, not a
canvas), the script replied, `transform` is false, the values of 6.0 are acceptable, and the element
is the one a click would reach: the gate classifies the **top** element, because it receives the
click.

### 6.3 Overlap, frames and covered elements

- **Covered element.** A transparent overlay over a "Pay" button receives the click. The gate
  classifies the top element. A top element with no name and no text over an element that would be
  risky is treated as unresolved (6.4): an invisible full-page layer is the clickjacking shape.
- **Iframes: the origin comes from CDP, not from the page.** In the isolated world the script sees
  only `iframe.src`, which is page-controlled and may no longer be where the frame is. So the gate
  asks the browser: a fixed `cdp` sequence (`Page.getFrameTree` for the frames and their
  `securityOrigin`, and `DOM.getNodeForLocation` with `DOM.describeNode` to find which frame is under
  the point; the exact methods are verified against Ardia's `cdp` pass-through in phase 0 or at
  implementation, and every parameter is a number or id the gate got itself). That origin is the one
  checked against the blocked and allowed origins before the click and the one the card names.
- **When a frame can be resolved:** only if it is one level deep (the top document and one frame),
  neither the frame nor any ancestor has a non-identity transform, and it is same-origin with the
  page, in which case the script descends once, mapping the point with the frame's
  `getBoundingClientRect`, `clientLeft`, `clientTop` and padding. **Anything else is unresolved:**
  a cross-origin frame, a frame nested in a frame, a transformed frame, a sandboxed frame.
- **Shadow DOM and canvas.** Unresolved unless the shadow root is open and the script can resolve
  through it.
- **Outside the viewport.** Refused ("scroll to it first"), never asked.

### 6.4 When the gate cannot tell: ask (O3)

An unresolved point is `blind_pointer`. At Act it asks. At Full auto it asks too, because with no
element the gate has no signal at all (a sensitive site, a payment button, a delete, a send). It is
never a blind click: the card says plainly what could not be read. Two things keep it from being one
card per click:

- **A per-frame grant, in the session set (5.1),** keyed by `(tab site, frame origin, kind)`: not by
  coordinates and not in the persistent `GrantBook` (whose key is the site alone). It is offered only
  when 5.1's conditions hold: never on a site the classifier marks sensitive, never in a run with
  an injection or taint, and only for the local user's own turn. It covers `pointer` actions in that
  frame or canvas only; a drag that ends in another frame is a new key.
- **A read of the page since the last navigation is required** before any coordinate action
  (`browser_snapshot` or `browser_screenshot`; the equivalent of `NEVER_SEEN` for refs). A Mono cannot
  click coordinates on a page it has not looked at.
- A per-turn cap: after three `blind_pointer` cards in one turn the gate refuses further ones until
  the user speaks again.

### 6.5 Check at action time: move, verify, then press

The page can change between classification and click, and **the move itself can change it**: a click
at a point is a `mouseMoved`, `mousePressed`, `mouseReleased` sequence, and a page can rearrange the
element under the pointer on `pointerover` or `mousemove` before the press. A re-resolve done before
the move does not see that. So, in this order:

1. resolve (6.1), classify, ask if needed (the card can wait minutes);
2. **after the card**, resolve again and compare the identity of the element (tag, role, name, href,
   form action, rounded rect, the order of the `elementsFromPoint` chain, the values of 6.0); a
   difference fails the call with the existing text "the element changed, take a new snapshot"
   (`fresh.rs:16`) and nothing is sent;
3. send `mouse move` to the point, alone;
4. **verify after the move:** resolve a third time and also read the deepest `:hover` element; the
   chain and identity must equal step 2's, and the deepest `:hover` element must be **exactly** the
   element step 2 resolved (the same node: not a child, not a parent). A child would let a wrong
   mapping (for example scaled by `devicePixelRatio`) land on a button inside a card that was
   classified harmless and still pass. Hovering fires `mouseover` handlers delegated on a parent
   (menus, tooltips); the gate accepts that, since the hover happens only after the classification
   and the card. A difference fails the call with the same text, and the pointer is left where it is
   (hover only, no press). This also re-proves the coordinate map on every action (6.0);
5. send `mouse down` and `up` (or the `click` that Ardia provides, see below), then read the tab URL
   as every act does (origin check "detected after", Ardia spec section 5) and clean up stray windows
   (`AU/popups.rs`).

**Confirmed 2026-12-02 with Ardia 0.7.0:** Ardia has separate `mouse move`, `down` and `up` (`down`
and `up` act at the current pointer position), so the gate uses them and the residual risk below
does not apply to single clicks. A double click is the one exception: two down/up pairs do NOT make
a double click (the page gets two clicks with detail 1 and no `dblclick` event), so the gate moves
to the verified point and then sends the single command `mouse dblclick <x> <y> left`.

**Residual risk, stated.** If Ardia has only a combined `click x y` that moves and presses in one
command, step 3 and step 5 are the same command and a page that rearranges itself on `pointerover`
between the move and the press is not caught; step 4 then compares the element **after** the click
(via `changes` in the reply and the URL check) and cannot undo it. If Ardia has separate `move`,
`down` and `up`, the gate uses them. Which it is, is item 2 of section 19. Optionally (phase 2) the
resolve script installs a `MutationObserver` in the isolated world on the document and the gate
reads, at step 4, whether the element at the point was added, removed or moved since step 2.

### 6.6 Drag

**Measured 2026-12-02 on Ardia 0.7.0: a native HTML5 drag cannot be checked with `:hover`.** During
a native drag (a `draggable` element) the deepest `:hover` element stays `html`, so the verify of
6.5 step 4 always fails for it; Ardia answers every `mouse move` of the drag, the final `mouse up`
and a `press Escape` with `input_not_delivered` although the page received them; and `Escape` is
NOT a reliable cancel (it cancelled the drag in 2 of 7 runs, only when the pointer had entered a
second element; otherwise the release at the neutral point dropped there). A drag made of pointer
events (no `dragstart`) behaves like plain moves and keeps the `:hover` verify. So:

- Before the press, a fixed script (`DRAG_RECORDER_SCRIPT`, in the isolated world, installed once)
  records trusted `dragstart`, `dragenter`, `dragover`, `drop` and `dragend` events (target path,
  `clientX`, `clientY`, a sequence number, the last 30 in a rolling buffer). The latest trusted
  `dragstart` is kept outside that buffer (with its sequence number, returned by
  `DRAG_EVENTS_SCRIPT` as `start`), so a long drag cannot push it out and make an HTML5 drag look
  like a pointer drag. A recorder that cannot be installed stops
  the call before the press.
- After the press and the first move, a trusted `dragstart` after the press means HTML5 mode. In
  that mode an `input_not_delivered` reply is accepted for a move only when `missing` is exactly
  `["mousemove"]`, and for the final release only when it is exactly `["mouseup|pointerup"]` and a
  `drop` or `dragend` event was recorded after the press. Any other failure fails the call.
- The drop point is checked by the events, not `:hover`: the move to the target is sent twice (the
  page's `dragover` can lag one move), and the newest event must be a `dragover` or `dragenter` on
  exactly the element resolved in 6.5 step 2 (not a child, not a parent) at exactly the rounded CSS
  point of the target. Otherwise the stop path below runs.
- The stop path (a failed check, a Stop, a failed command) depends on what the recorder said.
  **HTML5 mode, or the recorder could not be read after the press (or the press itself failed so
  the mode was never read): no `Escape`, a move back to the SOURCE point twice, then the release
  there.** Measured 2026-12-02 on Ardia 0.7.0 on a page whose document accepts drops everywhere
  and whose items have click listeners: without `Escape`, moving back to the source point twice
  and then `mouse up left` dropped ON THE SOURCE element itself in 8 of 8 runs (`drop on i1`),
  never on the drop zone or elsewhere, even when the drag had passed over the drop zone, and
  never produced a click on the source (an HTML5 drag generates no click); the second identical
  move makes the `dragover` land on the source before the release. With `press Escape` before
  moving back, the drop landed where the pointer was when `Escape` was sent in 2 of 2 runs (once
  on the drop zone, once on `html`), because after `Escape` further moves no longer delivered
  drag events: `Escape` is harmful in HTML5 mode. After the release the recorder is read: when
  the newest `drop`, `dragover` or `dragenter` before `dragend` is on the source element at the
  source point, the text says the button was released on the source, where it started, and the
  page saw the drop back on the source; otherwise (events unreadable or saying anything else) it
  says the outcome is unknown and where the button was released. The neutral point is not used
  for HTML5. **Pointer drag mode (the recorder was read and showed no `dragstart`)** keeps the
  old stop path: `Escape` (harmless there), a move to the neutral probe point and the release
  there, never on the source (a release on the source could click it); if the move fails, the
  button is released wherever the pointer is, and the text says the drop may have happened at the
  neutral point. In no mode does the text claim the drag was cancelled. When the final release
  itself was sent but not delivered and the page shows no drop or end of the drag (or its events
  cannot be read), the gate does not release again: it says the button was released at the drop
  point and the result is unknown. The result of a completed HTML5 drag says whether the page
  recorded a `drop`.
- **Residual risk, stated.** Between the `drag_events` confirmation of the drop point and the
  `up` in `drag_press` there is a gap in which the page can change the DOM by a timer, so the
  element under the drop point may no longer be the one that was confirmed. It is the same level
  of risk as the old `:hover` check had before the press.

`browser_drag` resolves **both** endpoints (6.0 to 6.5, each with its own verify) and is classified
as the stronger of:

- the **press** at the source, as a click on the source element;
- the **drop** at the target, as what dropping there does: onto a text field it is typing the
  dragged data (below); onto a file input or a drop zone it is `upload` (always ask); onto a
  draggable list it is a reorder (a plain act).

**What is dragged is content the gate cannot see.** A text selection or a link dragged into a field
is the same case as paste (`AU/fresh.rs:436`, `is_paste_chord`, "text the gate never sees"): it is
judged as **typing with unknown content**. If the run has read any page on another origin, the drop
is `tainted` (never granted, asks even at Full auto); if the run has read nothing on another origin it
is plain typing into that field, with the field's own rules (password and one-time-code fields are
refused). A drag whose source and target are in different frames of different origins is `tainted`
whatever the run read.

- A drop whose target is unresolved asks as `blind_pointer`. A drag whose end point is outside the
  viewport is refused: it would leave the page (to the tab strip, the bookmarks bar or the desktop).

## 7. Snapshot: refs for clickable elements without a role

**Root cause of the trigger case.** `snapshot` lists accessibility nodes, so a `div` that is
clickable only by a handler or `cursor: pointer`, or whose only content is a background image, has
no role and no ref. The Mono sees it in a screenshot and cannot name it.

Two layers, so the fix does not depend on a change in Ardia.

1. **Ask Ardia first.** Whether `ardia browse snapshot` has an option that includes
   cursor-interactive or clickable elements is not known from the repository. Agent-browser, whose
   command set Ardia follows, is believed to have one; **not verified**. If it exists, the gate
   passes it as a constant flag and the elements get normal `eN` refs with every existing guarantee.
2. **Gate-side candidates (always).** After `snapshot -i` the gate runs one fixed `eval --isolated`
   script (`CLICKABLE_SCRIPT`). It returns up to 80 candidates: visible elements with `cursor:
   pointer`, `tabindex >= 0`, an `onclick` attribute, or a role-less `div`, `span`, `li`, `img` or
   `svg` with a background image. Each has tag, text or `aria-label` or `title` or `alt` (80 chars),
   rect and centre. The gate numbers them `g1`, `g2`, ... and appends them to the snapshot text:
   `- clickable "Add to cart" [ref=g3] (div, 120x40)`.
   - **"Not already covered by an Ardia ref" is an approximation.** The script does not know
     Ardia's refs. It skips an element when it or an ancestor has an explicit ARIA role, or is an
     `a`, `button`, `input`, `select`, `textarea`, `summary` or `[tabindex]` element, since those are
     what the accessibility snapshot lists. Some candidates will duplicate an `eN` ref; the Mono
     prefers the `eN` ref, which keeps the stronger guarantees, and a duplicate costs nothing.
   - The label is page text: `strip_invisible`, `redact_secrets`, the fence and the injection scan
     apply as for the rest of the snapshot (`defense.rs`).
   - **Acting on `g3` is a pointer action** at the candidate's centre through section 6. The gate
     never trusts the candidate list for a decision, only as a handle, and it adds a check: the
     `elementsFromPoint` chain at the centre must contain exactly that candidate (compared by the
     identity of 6.5), else the call fails with "the element changed, take a new snapshot".
   - `g` refs belong to the snapshot epoch (a navigation or reload invalidates them). `browser_click`,
     `browser_hover` and `browser_drag` accept them; `type`, `fill` and `press` with a ref do not.

The cost is one `eval` per snapshot, counted against the work budget (`gate.rs:75`). When the script
fails or `eval` is unavailable, the snapshot is returned unchanged with a note that role-less
elements are not listed.

## 8. Unknown commands

Ardia adds commands over time. One the registry does not contain must not vanish and must not run
silently. It also must not run **before** the rules that never ask.

### 8.1 The tool

`browser_command`: `{command: string, args: string[], purpose}`. It runs `ardia browse` only. It is
the one tool whose class is data-driven (`unknown`). `command` must match
`^[A-Za-z][A-Za-z0-9._-]{0,63}$` and is lowercased and trimmed for lookup.

### 8.2 The registry lookup comes first, with aliases

- The lookup uses the registry's names **and its alias table** (section 3: `goto`, `visit`,
  `navigate`, `key`, `evaluate`, `js`, `script`, `snap`, `refresh`, `scrollintoview`, `scrollinto`,
  `text`, `dblclick`, `uncheck`, ...). A known command, by name or alias, is routed to its typed
  handling: `browser_command {command: "goto", args: ["https://x"]}` is `browser_navigate` and goes
  through `unsafe_address` and the origin checks; `evaluate` is `browser_eval` and asks as a power
  tool. A known command whose typed form needs arguments the generic form cannot carry is refused
  with "use `<tool>`".
- **Reserved names (from phase 2).** In phase 2 the commands `cookies`, `storage`, `route`,
  `unroute`, `network`, `clipboard`, `download`, `eval` and their aliases, `addinitscript`,
  `removeinitscript`, `cdp`, `batch` and `pushstate` have no typed tool yet, so without a rule they
  would fall into `unknown` and could earn a session box that 5.1 denies them. So the registry holds
  a list of **reserved names** that never reach `unknown`:
  - (a) a reserved name goes to its own class (`power`, or `user_data` for `download`), always asks
    and never offers a session box, whatever the tool that carries it;
  - (b) a reserved name whose effect **outlives the call** and that the gate cannot yet clean up
    (`route`, `unroute`, `network`, `addinitscript`, `removeinitscript`) is answered "a dedicated
    tool comes in a later phase" with no card and no run, until that tool exists (`browser_route`
    and its cleanup at conversation end, phase 3). A route made through `browser_command` would not
    be tracked and would not be removed at the end of the conversation;
  - (c) the other reserved names ask as in (a), with the verbatim command line, until their typed
    tool replaces them (phase 3).
- A test keeps the alias table honest: every head word that `flow_model::kind_of` maps to a step kind
  must appear in the registry as a name or alias (the list is a shared `const` the test iterates).

### 8.3 Addresses are checked before anything runs, and a hit refuses

For a command that is **not** in the registry, every argument is inspected **before the card, and
before any grant lookup**: the address check runs first, on every call, and a session grant (5.1) is
looked up only after it passes. A call that a grant answers shows no card, so "before the card" alone
would let a grant skip it.

- an argument that parses as a URL with a scheme must pass `unsafe_address` (`gate.rs`: http or https
  with a host only; `javascript:`, `data:`, `file:`, `about:` and `chrome:` are refused);
- an argument that looks like a host or a path to one (`//host/...`, or `name.tld[:port][/...]`) is
  treated as an address and checked the same way;
- every address, and every host so found, is checked against the Mono's **blocked origins** and, when
  the Mono has an allowed list, against it (`gate/origins.rs`);
- a hit **refuses the call with a tool error and shows no card**: blocked origins are a hard rule of
  the user, not a question, exactly as for `browser_navigate` (Ardia spec section 5, "Checked before
  the call").

This closes the case where `goto https://blocked.example` fell into the unknown branch, the user
allowed it and the page loaded before the "detected after" check ran. The check cannot find a
destination the command reaches by other means (a command that clicks a link by text, a redirect, a
script); for those the origin check after the call still applies (Ardia spec section 5), and the
card says "zptah could not tell where this goes".

### 8.4 Unknown means ask

If the command is neither in the registry (nor reserved, 8.2) nor refused by 8.3, it is `unknown_command`: `Tier::Always`
(and `answers_itself` false for it, section 5), ReadOnly denies, Act and Full auto ask. The card shows
the **verbatim** command line as the gate will run it (`ardia browse --session <s> --json <command>
-- <args>`), each argument on its own line, the tab's site and "zptah does not know this command, so
it cannot tell what it does." In phase 2 the card has **no** session box. From phase 3 the "Always
allow in this session" box is offered for the exact argv only, only for a non-reserved command whose
first run returned no page data (5.1, condition 5). The audit stores the argv clipped and passed through `redact_secrets`. The output is data:
cleaned, fenced, scanned and tainted like a page read.

### 8.5 Limits of "every command", stated

- **Arguments that start with `-` are refused** (`plain_value`, `BD/ardia/runner.rs:90-110`), because
  they would be read as options even for commands the gate does not know. Many real commands take
  flags, so an unknown command with flags cannot be run through this tool. A structured `flags`
  field with a deny list (`--session`, `--profile`, `--tab`, `--target`, anything that changes where
  or as whom the command runs) can be added once the owner confirms the flag sets (section 19, item
  16). Until then this is a limit of the "every command" goal, not a security feature.
- **Only `ardia browse` is reachable through the generic tool.** `ardia call` is not (8.6), and the
  other top-level `ardia` subcommands (`tabs`, `events`, anything else) are reachable only where the
  registry has a typed tool for them. Since the shell stays denied (section 12), a subcommand with no
  typed tool cannot be run at all. That is a gap against the owner's goal and is listed in section
  19, item 18.

### 8.6 `ardia call` and the admin class

`ardia call` reaches the whole browser: every profile, windows, settings, `apply`, `tabs.input`,
userscripts, hooks and config. One card with raw JSON parameters could install something that runs on
every page, banks included, and outlives the conversation. So:

- `browser_command` has **no `call` family**. There is no phase 2 tool that takes an arbitrary
  `call` method.
- The `call` methods the gate needs are typed tools in the registry, one by one, each with its class:
  window and tab methods as `own_tab` or `user_tab`, history, bookmarks and downloads as `user_data`,
  and the administrative ones as the class **`ardia_admin`**.
- `ardia_admin` is **phase 5** and is not built until the owner confirms the admin command set (section
  19, item 15). When it is, each tool of the class: asks at Act and Full auto, is denied at ReadOnly,
  is **never granted and excluded from the session box**, and its card says "this change persists
  beyond this conversation" with a **readable diff** of what changes (the setting's old and new
  value, the userscript's match patterns and the first lines of its code, the hook's trigger), not
  raw JSON.

## 9. Registry and tool list

One table in a new module `BD/ardia/commands.rs` replaces `TOOLS`, `ACT_TOOLS` and
`ALWAYS_BLOCKED_TOOLS` as the source of truth. A row: tool name, aliases, `ardia` argv shape, class,
argument schema (the MCP definition), whether it resolves a target (ref, `g` ref or point), the
classifier inputs it builds and its level table (section 5) as data. Generated from it:
`Policy::evaluate`, `Policy::offers`, `disabled_tools_ardia_for`, the MCP `tools/list`, the dispatch
in `call_tool` (`upstream.rs:619`), `may_repeat` (`upstream.rs:136`) and the tier function
(`tier_of`, `trust.rs:207`), which today is a hand-written `match` on the extension-era classifier
names (`classifier_name`, `AU/act.rs:70`) and becomes a lookup in the registry.

New tools, by phase (names `browser_*` kept, Ardia spec section 5):

| Tool | Class | Ardia command | Phase |
|---|---|---|---|
| `browser_mouse` | pointer | `mouse ...` (to confirm) | 1 |
| `browser_drag` | pointer | drag (to confirm) | 1 |
| `browser_hover` (adds `x,y`, `g` ref) | pointer or act | `hover` | 1 |
| `browser_click` (adds `g` ref, `double`, `button`) | act or pointer | `click`, `dblclick` | 1 |
| `browser_command` (no session box; reserved names never reach `unknown`, 8.2) | unknown, reserved | any `browse` command | 2 |
| session box for unknown commands (non-reserved, no page data on the first run) | unknown | n/a | 3 |
| `browser_press` (chords) | chord | `press` | 2 |
| `browser_keyboard` | act | `keyboard type` | 2 |
| `browser_get`, `browser_find`, `browser_wait` | read | `get`, `find` (locate), `wait` | 2 |
| `browser_dialog` | act | dialog command (to confirm) | 2 |
| `browser_tabs` (more actions) | own_tab, user_tab | `tab ...`, `tabs.*` | 2 and 3 |
| `browser_resize`, `browser_window` | power or user_tab | window commands (to confirm) | 3 |
| `browser_route`, `browser_unroute` | power | network routing (to confirm) | 3 |
| `browser_eval`, `browser_cdp` | power | `eval`, `cdp` (the Mono's) | 3 |
| `browser_storage`, `browser_cookies` | power | storage and cookies (to confirm) | 3 |
| `browser_history`, `browser_bookmarks`, `browser_downloads` | user_data | `ardia call` methods (to confirm) | 3 |
| admin tools | ardia_admin | `ardia call` methods (to confirm) | 5 |

The gate's own internal uses of `eval` and `cdp` (`FOCUS_SCRIPT`, `POINT_SCRIPT`,
`CLICKABLE_SCRIPT`, the calibration scripts, `Target.getTargets`, `Page.getNavigationHistory`,
`Target.closeTarget`, the frame methods of 6.3) stay internal and fixed; the Mono's `browser_eval` and
`browser_cdp` are separate tools with their own class and card.

## 10. Key chords and the clipboard

`browser_press` already takes a `key` that may be a chord, and the gate already classifies Enter,
Space, Delete, printable keys and paste (`AU/fresh.rs:378-451`: `chord_key`, `chord_modifiers`,
`is_printable_key`, `is_submit_key`, `is_delete_key`, `is_paste_chord`, `key_text`). Phase 2 adds a
**chord table** next to them. It is **default-deny by shape**: only the keys listed as plain are
plain; everything else is an unknown chord and always asks. Evaluation order:

1. **Submit keys.** A chord whose key is Enter in any chord (`Enter`, `Control+Enter`, `Meta+Enter`,
   `Shift+Enter`; `is_submit_key`, `fresh.rs:401`) is classified by the existing submit logic (a
   form submit, or a send in a composer such as Gmail or Slack), **not** by the catch-all below:
   `Control+Enter` and `Meta+Enter` send a message and must not be an ungrantable always-ask.
2. **Plain keys:** a printable character (with Shift), the arrows, Home, End, PageUp, PageDown,
   Tab and Shift+Tab, Backspace, Delete, Escape, Space, Insert. As today.
3. **The table:**

| Chord kind | Examples | Decision |
|---|---|---|
| Select all, undo, redo, find in page | `Control+a`, `Control+z`, `Control+f` | act, plain |
| Copy and cut | `Control+c`, `Control+x` | act; writes the clipboard if Ardia shares the OS one (to confirm): asks once with the session box (5.1) |
| Paste | `Control+v`, `Shift+Insert` | as today (text the gate never sees: typing with unknown content, like a drop in 6.6); asks when the focus is a field the typing rules would ask about |
| Zoom | `Control+=`, `Control++`, `Control+-`, `Control+0`, `Meta` forms | `Tier::Always`, session box allowed (the chord changes the coordinate system of 6.0) |
| Browser shortcuts on tabs and windows | `Control+w`, `Control+t`, `Control+n`, `Control+Shift+n`, `Control+Shift+t`, `Control+Tab`, `Control+1..9`, `Meta+w`, `Meta+q`, `Alt+F4`, `Control+Shift+Delete` | `user_browser`, always ask, no session box |
| Browser shortcuts that open tools or other pages | `F12`, `Control+Shift+i`, `Control+Shift+j`, `Control+Shift+c`, `Meta+Alt+i`, `Control+u`, `Control+l`, `Control+d`, `Control+h`, `Control+j`, `Control+p`, `Control+s`, `Alt+Left`, `Alt+Right` | `power_tool` or `user_browser`, always ask, no session box |

4. **Everything else is an unknown chord and always asks (no session box):** every `F1` to `F24`
   key without a modifier (`F5` reload, `F6` address bar, `F7` caret browsing, `F11` full screen,
   `F1` help, `F3` find), `ContextMenu`, `BrowserBack`, `BrowserForward`, `BrowserRefresh`,
   `BrowserHome`, the `Media*` keys, `Print`, `Pause`, and any `Control`, `Meta` or `Alt` chord not
   in a row above. The table covers modifier-less keys too, which the first draft's catch-all missed.

Whether `ardia browse press` goes to the page only (a CDP key event, where browser shortcuts do not
fire) or to the browser UI is **not known** (section 19, item 5, needed for phase 2). The
table does not wait for the answer: it classifies by what the chord would do if the browser handled
it, so it is safe in both cases, and the card says "may be handled by Ardia itself". Other clipboard
commands, if Ardia has them, are `unknown` until added. The gate never returns clipboard content to
the Mono without a card.

## 11. Taint, injection and audit

**Taint and injection** keep the Ardia spec's rules (section 6, "Approval policy"):

- Every reply of a new tool that carries page data (get, find, eval, cdp, storage, cookies, history,
  unknown commands, the labels of `g` refs) passes `strip_invisible`, `redact_secrets`, the injection
  scan and the fence, and counts as a read (`note_read`, `AU/act.rs:304`). A detected injection flags
  the run (`flag_injection`, `AU/act.rs:316`).
- After an injection, a pointer action on an unresolved target asks and the session box is not
  offered or honored; a drag, drop or chord that moves text asks. Plain resolved clicks do not ask,
  as for refs.
- Data read on one site and put in another by a **drag**, a **paste** or `browser_keyboard` is
  `tainted` exactly like typing it (never granted); a drop of content the gate cannot see follows
  6.6.
- `browser_eval`, `browser_cdp`, `browser_storage` and `browser_cookies` are the sharpest exfiltration
  and persistence tools. Besides the card, the **result** is read data, and the **script text** is
  checked for a literal address on a blocked origin (a line on the card; a hit is shown, not a
  refusal, because the user is deciding with the text in front of them).

**Audit.** Rows keep `DecisionAudit` (`trust/audit.rs:107-121`) and gain `command` and its class,
`resolved` (for a pointer action the element it hit and the point in CSS px), `verbatim` (for
`unknown`, `power` and `ardia_admin`: the argv as sent, clipped to 2,000 characters and passed
through `redact_secrets`; typed values stay masked by `typed_summary`) and the tier letter `K` for
always-ask rows. `AuditDecision` keeps its values and gains `AskedAllowedSession` and
`SessionGrant` (section 5.1). `FullAuto` never appears on an always-ask row.

## 12. The shell stays closed, and nothing is lost

`SHELL_DENY` (`B:34,521`) and the audit flag of `shell.rs:37` stay unchanged: a guard against going
around the gate, not a boundary (Codex only gets a sentence, a Mono can wrap a call in a form the
detector misses, and Ardia has no per-caller Control, Ardia spec 12b). It costs no capability for
the commands the registry and `browser_command` cover. It does cost two things, stated in 8.5: a
command with flags that the gate does not know, and `ardia` subcommands outside `browse` that have no
typed tool. The Mono's instructions (`B:797-834`, `soul_rules.rs`) change to list the new tools, to
say "there is no command you need the shell for: use `browser_command` and the user will be asked",
and to stop saying that route, unroute and resize are unavailable. The honest limit stays: while
Ardia runs with Control on, any local process can drive it (Ardia spec section 13).

## 13. Threats and mitigations

| Threat | What it does | Mitigation |
|---|---|---|
| **Wrong coordinate system** | The gate resolves element A and the click lands on B (CSS vs device pixels, zoom, window offset, screenshot scale) | CSS px parameters converted by the gate; `POINT_SCRIPT` returns dpr, visual viewport and size; refuse on pinch zoom, offset or a size that differs from the latest screenshot; runtime hover-match calibration per tab; hover verify on every action; zoom chords always ask (6.0, 6.5) |
| **Coordinate click on a covered element** | A transparent layer over a risky control | The gate classifies the **top** element; an unnamed overlay over a risky element is unresolved and asks (6.3) |
| **Click inside an iframe** | Cross-origin content cannot be read; `iframe.src` is page-controlled | Origin from CDP, not from the page; only a one-level, same-origin, untransformed frame is resolved; the rest is unresolved and asks; the frame's origin is checked against the blocked list (6.3) |
| **The move changes the element** | `pointerover` or `mousemove` rearranges the page before the press | move, then verify (resolve again plus `:hover`), then press; residual risk with a combined click stated (6.5) |
| **Drag-and-drop exfiltration** | Dragging text or a link into a field or drop zone on another origin | Both ends resolved and verified; a drop is typing with unknown content, `tainted` when the run read another origin; a file drop zone is `upload`; cross-origin drag is `tainted`; end points outside the viewport refused (6.6) |
| **Key chords on the browser** | `Control+w` closes the user's tab, `F12` opens devtools, `Control+Shift+Delete` clears history, `F6`/`F5`/`F11` act on the browser | Default-deny chord table: shortcuts and every non-plain key always ask, no session box (section 10) |
| **Tab or window management reaching the user's tabs** | List, focus or close tabs the user owns | The ownership rule (Ardia spec section 4) stays; any other id is `user_tab`: a card with title and address, always ask, no grant. Closing the user's tab is a card, not a refusal (O2). Focus stealing is undone by the existing guard |
| **Clipboard** | Copy overwrites what the user copied; paste inserts a password from the clipboard | Copy and cut ask with the session box; paste is judged as typing and asks on sensitive fields; the gate never returns clipboard content without a card |
| **`browser_route`** | Routes outrank origin rules, can fulfil a blocked origin with chosen content or add headers | Always ask with the full rule (pattern, action, body size, headers); the pattern is glob-matched against the blocked list, the allowed list and the sensitive-site table before the card: a blocked origin or one outside the allowed list is refused with no card, a sensitive site asks with no box (5.1, "Route grants"); the exact-rule session box (O4), keyed by the rule with no site, because the tab's site says nothing about what a session-long rule touches; routes the gate created are removed at conversation end and tab close and listed in the Browser tab; until `browser_route` exists in phase 3, a route sent through `browser_command` is refused as reserved (8.2), since it would not be tracked or cleaned; the origin check after every act still runs |
| **`browser_resize`** | Reshapes the user's real window | Always ask; the exact-size session box; the card names the window; it applies to the Mono's own window unless it is a `user_tab` action |
| **`eval` and `cdp`** | Arbitrary code | Always ask, no session box, verbatim script on the card with a hash; the fixed gate scripts stay separate |
| **Unknown command with a harmful meaning** | A new command deletes data or opens a socket | Addresses checked first, before any grant lookup, and a blocked or non-http one refused (8.3); reserved names (cookies, storage, route, clipboard, download, eval, ...) never fall into `unknown` (8.2); always ask with the verbatim command; ReadOnly denies; the session box only from phase 3, only for a non-reserved exact argv whose first run returned no page data, only on a clean run |
| **Alias bypass** | `goto https://blocked.example` is "unknown" and runs after one OK | Alias table in the registry, tested against `flow_model::kind_of`; address pre-check for every unknown command (8.2, 8.3) |
| **Persistence through `ardia call`** | A userscript or hook that runs on every page and survives the conversation | No `call` family in `browser_command`; the `ardia_admin` class: always ask, a readable diff, "persists beyond this conversation", never granted, outside the session box, phase 5 only (8.6) |
| **Argument injection** | A value read as a flag or a second command | `--` after every value, `plain_value` and `literal_value`, a strict pattern for `command`, no flags for unknown commands (8.1, 8.5) |
| **Blind clicking** | The Mono clicks coordinates it guessed | A read since the last navigation is required; unresolved points ask, never click silently; a per-turn cap (6.4) |
| **A grant that outlives its safety** | A session grant is used after the run read another site's data or on a bank site | Conditions re-checked at use (injection flag and `has_foreign_reads`, 5.1); the address check runs before the grant lookup on every call; session-only and in memory; excluded classes (5.1) |
| **Cost and loops** | Spam of pointer actions or evals | The work budget and one-call-at-a-time rules stay (`gate.rs:75-78`); resolve and verify scripts count against it |
| **Page text on a card** | A name that looks like an instruction | Labels pass `clean()` and quoting (`copy.rs`); the verbatim command is rendered as code |
| **A new tool skips the classifier** | A tool without a class runs | The registry is the source of the dispatch, the lists and the tier; two-way tests (section 16) |

## 14. Approval card

The cards keep the existing shape (`copy.rs`, `trust/approval.rs`, desktop, web and phone) and gain
action kinds in `ActionDesc` (`copy.rs:78`): `PointClick` ("click at (412, 318) on {site}: {role}
{name}", the resolved element, whether it is covered, or "zptah could not tell what is at (412, 318):
{why}" with the frame origin from CDP), `Drag` (both ends and an arrow), `Chord` ("press {chord}",
and for a browser shortcut "this may be handled by Ardia itself: {what it would do}"), `Power`,
`Route`, `Resize` (the verbatim parameters, each with a sentence of what it can do), `UserTab`
(title, address and the operation, including "close your tab") and `UnknownCommand` (the verbatim
command line, each argument on its own line, and "zptah does not know this command"). `ArdiaAdmin`
(phase 5) shows the diff of 8.6.

The cards of always-ask tools show **no** "allow in this conversation". Where 5.1 allows it they show
"Always allow in this session" with the scope in words ("this exact rule: block `*.ads.example`";
"this exact command line"; "clicks inside this frame of {site}"), unchecked by default and omitted
when a condition of 5.1 fails. English and Vietnamese strings (`Lang::En`, `Lang::Vi`), no em dash.

## 15. Failure modes

- **Ardia slow or gone.** A call that failed because Ardia went away is repeated only if its class is
  read or navigate (`may_repeat`, `upstream.rs:136`, derived from the registry). Every pointer,
  chord, power, user and unknown command is **never repeated**, and a command sent whose outcome is
  unknown says so ("the result of this action is unknown ... NOT repeated", `AU/act.rs`, `run_act`).
  The resolve and verify scripts are reads and may be repeated once.
- **Resolve, verify or calibration fails or times out.** `eval` unavailable, a timeout, an unparsable
  reply, `:hover` not updating: the point is unresolved or the coordinate feature is off for that tab.
  The gate never skips the check to keep going.
- **Element changes between classify and click.** Re-check and move-verify (6.5): the call fails,
  nothing is pressed, the Mono is told to take a new snapshot.
- **Card waits for minutes.** The same re-check runs after the card (as `after_card`, `AU/act.rs:594`).
- **Ardia lacks a command.** Exit 1 with `code: "unknown_command"` (Ardia spec 12b): the gate says
  "this Ardia version does not have `<command>`; update Ardia" and audits it. It does not retry with
  another command.
- **A command opens a window or popup.** The watch before and after (`AU/popups.rs`) runs for every
  pointer, chord and unknown command that can.
- **Stop.** Kills the in-flight `ardia` process as today (Ardia spec section 9). A drag stopped
  between `down` and `up` is released by mode (6.6). For a native HTML5 drag, or when the recorder
  cannot be read, there is no `Escape` and no neutral point: the gate moves back to the source point
  twice and releases there (measured on Ardia 0.7.0: the drop landed on the source in 8 of 8 runs,
  and with `Escape` first it landed where the pointer was in 2 of 2), then reads the recorder and
  tells the Mono whether the page saw the drop back on the source or that the outcome is unknown. For
  a pointer drag (the recorder showed no `dragstart`) the gate must not click the source: it sends
  `Escape`, moves to a **neutral point**, a probe element from the calibration of 6.0 that has no
  handler, and releases the button there (if the move fails, the button is released wherever the
  pointer is), and the text says where it was released and that a drop may have happened there. A release on another element can still
  dispatch a `click` on the nearest common ancestor of the press and release targets; choosing a
  neutral element makes a handler there unlikely, and the gate says so rather than claiming the click
  cannot happen. The "up at the source" of the first draft is dropped.
- **Budget spent.** No command starts; "NOT started" as today (`budget.rs`).
- **Registry and Ardia drift.** If Ardia can list its commands (section 19, item 1), the Browser tab
  warns; unknown commands still ask.

## 16. Tests

CI runs on Linux and Windows and has no Ardia, so nothing needs a real one (Ardia spec 12a). No test
depends on timing, macOS, Keychain, WKWebView or Metal (`CLAUDE.md`).

- **Fixtures** in `BD/ardia/fixtures/`: `mouse_click.json`, `mouse_move.json`, `drag.json`,
  `point_resolve_link.json`, `point_resolve_button.json`, `point_resolve_covered.json`,
  `point_resolve_iframe.json`, `point_resolve_canvas.json`, `hover_probe.json`,
  `clickable_candidates.json`, `command_unknown.json` (exit 1, `code: "unknown_command"`),
  `dialog_*.json`, `route_*.json`, `tabs_user_list.json`. They are hand-written from the section 3
  shapes first and marked so in a line of the fixture folder; recording them from a real Ardia on the
  owner's machine is a bonus, not a blocker, because phase 1 verifies itself at run time (6.0).
- **Fake page** (`fake_page.rs`): elements get a rect, a z order, a frame and a transform flag; the
  fake answers `POINT_SCRIPT`, `CLICKABLE_SCRIPT`, the calibration scripts and the `:hover` read from
  them, and answers `mouse` by acting on the top element. A **scripted sequence** returns a different
  element on the second or third resolve, so TOCTOU and move-verify are tested by order of calls, not
  by time. A knob sets the fake's coordinate convention (CSS, device pixels, offset window) so the
  calibration is tested against all three, including "none matches: refused". **Exact-match tests
  (6.0, 6.5):** a fake whose wrong mapping lands on a child of the resolved element (a `Delete`
  button inside a card `div`) fails the verify and sends no press, both in calibration and on a
  single action; a deepest `:hover` that is a parent also fails; a probe larger than 120x120 px or 2%
  of the viewport, or one that a wrong mapping would also hit, is not used; with fewer than two
  discriminating probes calibration is refused.
- **Eval set:** the fake's assert is the closed set of fixed gate scripts (6.1); a test checks the
  set equals the `const` list and that the Mono's `browser_eval` is never one of them.
- **Class and level table** (table-driven, pure): for every tool of the registry and each of the three
  levels, assert allow, ask or deny against section 5, and the session-box column.
- **Registry two-way tests** (not a trivial "has a class" check, which a required field makes
  vacuous): (a) every registry row is reachable in the dispatch of `call_tool` and every arm of
  `call_tool` has a registry row; (b) `tier_of` is generated from the registry and equals it for every
  tool and every `browser_tabs` action; (c) `Policy::offers`, the MCP `tools/list` and
  `disabled_tools_ardia_for` are consistent with the level table; (d) every alias head word of
  `flow_model::kind_of` is in the registry. A drift test against Ardia's own command list can only
  run on recorded fixtures (item 1 of section 19) and is skipped, with a stated reason, until they
  exist.
- **`answers_itself` and tiers:** for every `Tier::Always` evaluation the Ardia path can build (upload,
  flow save, tab takeover, route, unroute, resize, eval, cdp, unknown command, user tab, user data),
  `answers_itself` is false at all three levels; with a `Tier::Always` evaluation and no categories
  it is still false.
- **Session grants:** the box is offered only when 5.1's conditions hold (a table test over class,
  categories, site kind, injection, taint and run origin); a grant of one scope does not cover
  another (`1280x800` vs `1280x801`; same pattern with another action; the same argv with one more
  argument; another frame origin); a grant is not honored once an injection or taint is flagged (the run stays
  flagged, so the test asserts it asks); the set is empty after
  `end_conversation`; nothing is written to the store; `never_granted` contains the four new
  categories and `offers_conversation` is false for them while `offers_session` is true where it
  should be; Full auto asks the first time and not the second.
- **Pointer:** a point click on a fake element classifies equal to the ref click on the same element
  (compare the `Evaluation`s); covered, cross-origin frame, nested frame, transformed frame, shadow
  and canvas are unresolved; outside the viewport is refused; blind click is refused; pinch zoom or a
  size that differs from the latest screenshot is unresolved; mismatch at the second resolve or the
  verify sends no press; Stop during an HTML5 drag sends no `Escape` and releases on the source (two moves, then `up`); Stop during a pointer drag sends `Escape` and releases at a neutral point.
- **Drag:** text into a field is typing with unknown content, `tainted` after a read on another
  origin; a file drop zone is upload; cross-origin is `tainted`; end outside the viewport refused.
- **Chords:** a pure table test for every row of section 10 and for every F key, `ContextMenu`,
  `Browser*` and `Media*` key (always ask); `Control+Enter` and `Meta+Enter` are submit keys and not
  always-ask; a modifier chord not in a row asks; the `Control` and `Meta` spellings.
- **Snapshot:** candidates get `g` refs; an element with a role ancestor or an `a`, `button`, `input`
  is skipped; labels are fenced; a `g` ref after navigation fails; the chain at the centre must
  contain exactly the candidate; a failing script returns the plain snapshot; a click on a `g` ref
  goes through the pointer path.
- **Reserved names and unknown-command grants:** `browser_command {command: "cookies"}`, `storage`,
  `clipboard`, `download`, `eval` and each alias never reach `unknown` and never offer a session box;
  `route`, `unroute`, `network` and `addinitscript` answer "a dedicated tool comes in a later phase"
  with no card and no run; in phase 2 an unknown command shows no box, in phase 3 only a non-reserved
  command whose first run returned no page data does, and a second command or one whose first reply
  carried page data does not; the registry's reserved list has a two-way test against the names the
  flow check guards (`flow_model::kind_of`).
- **Route grants:** the key has no site (the same rule on two tabs of different sites is one grant);
  a pattern matching a blocked origin, or a wildcard that can match one, is refused with no card; a
  pattern that can fall outside the allowed list is refused with no card; a pattern matching a
  sensitive site asks with no box; the glob check runs again when a grant is used; a changed body or
  header hash is another rule.
- **Address check before grants:** with a live grant for an exact argv, the same argv with a blocked
  or non-http address is still refused (the check runs before the grant lookup on every call), and
  a grant hit shows no card but did run the check.
- **Foreign reads:** `has_foreign_reads(site)` is false after reading only the tab's own domain, true
  after a read of another domain, computed at card time and again at use (a grant made clean is
  ignored once a foreign read appears), and false again after `begin_run` and `end_conversation`; an
  empty `begin_run` message means the run is not the user's own, so the box is not offered.
- **Unknown command:** asks at Act and Full auto with the verbatim argv; denied at ReadOnly;
  `goto https://blocked.example` (and every alias) is refused with no card; a bare host and a
  `//host` argument are checked; a `javascript:` argument is refused; a known command through
  `browser_command` is classified as its typed tool; a `command` outside the pattern is refused; an
  argument starting with `-` is refused; there is no `call` family.
- **Always-ask at Full auto:** route, unroute, resize, eval, cdp, user-tab and user-data calls ask at
  Full auto; closing the user's tab is a card.
- **Updates to existing tests that assert the old behavior:** `BD/tests.rs:157-197,252-253`,
  `gate/tests.rs:22,176,314`, `ardia/tests.rs:1689-1808`. A test that still passes only because it
  asserts the old "never available" text is a failure, not coverage.
- **Verification** follows `CLAUDE.md`: `cargo fmt`, `cargo nclippy -p monocode-core`, only the
  related tests, once, in one pass.

## 17. Phased plan

Each phase is releasable, adds to the registry only and keeps earlier behavior.

- **Phase 0, spike (no product code, optional for phase 1).** On a machine with Ardia, record what
  section 19 asks, replace the hand-written fixtures, and record the two preconditions below.
- **Phase 1, unblock the trigger case, behind the runtime calibration of 6.0.** (a) `CLICKABLE_SCRIPT`,
  `g` refs in `browser_snapshot`, `browser_click` on them (section 7); (b) `POINT_SCRIPT`, the CSS
  coordinate system with the `CoordMap`, the hover-match calibration, `browser_mouse` (`move`,
  `click`, `double_click`, `right_click`), `browser_hover` with `x,y`, `browser_drag`, move-verify-press
  (6.5), the cards `PointClick` and `Drag`, the audit fields, the `blind_pointer` category with the
  session grant of 5.1 and the blind-click guard; (c) the registry module with the existing tools
  moved in with no behavior change, the two-way tests, and `answers_itself` honoring `Tier::Always`.
  **Preconditions of phase 1 (owner decision 2026-12-02):** phase 1 merges first, fail closed, and the
  syntax and coordinate system of `ardia browse mouse` and drag (section 19, items 2 and 3) are verified
  with real Ardia in a local session before any release. Until that session the pointer tools are
  unverified against real Ardia: every reply that is not understood, and a calibration that does not
  match, turn the feature off for the tab (nothing is pressed). The calibration is
  what makes the code safe whatever the coordinate answer is (a wrong coordinate space turns the
  feature off for the tab, never into a wrong click). Whether chords go to the browser UI (item 5) is
  **not** a phase 1 precondition: chords are not in phase 1 and the chord table is safe either way; it
  is needed for phase 2 and only decides whether the shortcut rows may later be relaxed. Not in
  phase 1: chords beyond today's, `browser_command`, the other always-ask
  tools, the session box for anything but `blind_pointer`.
- **Phase 2, the rest of the everyday commands.** `browser_command` with the alias table, the list of
  reserved names (8.2, so `cookies`, `storage`, `route`, `clipboard`, `download` and the rest never
  reach `unknown`; route-like ones answer "a dedicated tool comes in a later phase") and the address
  pre-check (section 8), with no session box; the chord table and clipboard rules; `browser_keyboard`,
  `browser_get`, `browser_find`, `browser_wait`, `browser_dialog`, `mouse` `down`, `up` and `wheel`;
  own-tab management; the session box for chords (zoom, copy, cut); the optional
  `MutationObserver`; the command-listing warning if Ardia has one.
- **Phase 3, the powerful and the personal.** `browser_route`, `browser_unroute` and `browser_resize`
  as always-ask with the exact-scope session box (the three leave `ALWAYS_BLOCKED_TOOLS`, which is
  deleted; the route box is keyed by the exact rule with no site and guarded by the glob check of
  5.1); the session box for unknown commands (non-reserved, first run returned no page data); `browser_eval`, `browser_cdp`, storage and cookies; user tabs and windows including
  closing the user's tab (a card); history, bookmarks and downloads; route cleanup at conversation
  end; the Browser tab's list of active routes and session grants.
- **Phase 4, copy and docs.** Prompt and soul rules (section 12), `FULL_AUTO_WARNING` and level
  explanations (`trust.rs:110-119`, including the upload sentence of open decision 6), the `gate.rs`
  module header, the Ardia spec's "Not exposed" paragraph (a pointer to this spec), the Browser tab
  text.
- **Phase 5, Ardia administration.** The `ardia_admin` class (8.6), only after the owner confirms the
  admin command set and approves its card.

Settings: none new.

## 18. Open decisions for the owner

Decided on 2026-12-02 and built into this spec: O1 session box (section 5.1); O2 closing the user's
own tab is an always-ask card with no session box; O3 unresolved point at Full auto asks, with a
per-frame session grant, not on sensitive sites, not after injection, never a blind click; O4
`browser_route` asks and the exact-rule session grant is allowed; O5 no grant for `user_data`.

Still open:

1. **The exclusion list of 5.1** is a proposal. In particular: should an exact, unchanged `browser_eval`
   script be allowed once per session? This spec says no.
2. **Copy, cut and paste:** the copy and cut box assumes Ardia shares the OS clipboard (item 6).
3. **Candidate limit and labels** for `g` refs (80, 80 characters): numbers chosen for cost, to be
   tuned on real pages in phase 1.
4. **Per-turn cap** of three `blind_pointer` cards (6.4): a guess.
5. **Run origin** (5.1, condition 4): where the app starts a run for a relayed or remote message, and
   whether the flag already exists, must be checked in the implementation PR; until wired the box is
   not offered.
6. **`answers_itself` and `Tier::Always`** (section 5) also makes upload and flow save ask at Full
   auto, which matches the Ardia spec and not the Full auto copy at `trust.rs:114`. Confirm that the
   copy is the thing to change.
7. **Flags for unknown commands** (8.5): add a structured `flags` field with a deny list, or keep the
   limit.

## 19. Commands to confirm

The sandbox that wrote this spec had no Ardia and did not run it. Everything below is **not**
established by the repository and must be confirmed with the owner, or by the phase 0 spike, before
the phase that needs it. Items marked **precondition** (items 2 and 3) must be verified with real Ardia
in a local session before any release that contains phase 1 (owner decision 2026-12-02: the phase 1 code
merges first and fails closed until then). Items 2, 3, 4, 12, 19 and 20 were confirmed on
2026-12-02 with Ardia 0.7.0 (the notes under each item).
The design does not depend on any single answer, because an unknown command asks (section 8) and
coordinate actions verify themselves (section 6.0).

1. **The complete command list of `ardia browse` and of `ardia call`**, and whether Ardia can print it
   (a `--help` form or a method), so the registry can be tested against it and the Browser tab can
   warn about commands zptah lacks.
2. **`ardia browse mouse`** (precondition): sub-commands (move, click, down, up, wheel, double and
   right click), arguments, the **coordinate space** (CSS pixels of the viewport, device pixels, or
   the window, relative to what origin), whether `click x y` is one command or move then press, how
   modifiers are given, and whether a background tab updates `:hover` after `mouse move` (6.0
   depends on it).
   Confirmed 2026-12-02 with Ardia 0.7.0: `mouse click <x> <y> [left|right|middle] [--count 1..3]`,
   `mouse dblclick <x> <y> [button]`, `mouse move <x> <y>`, `mouse down [button]`,
   `mouse up [button]` and `mouse wheel <dy> [dx]`. Coordinates are CSS pixels of the layout
   viewport (identity map), verified at `devicePixelRatio` 1, 2 and 3 (`set viewport w h scale`):
   a move to (330, 30) put `:hover` exactly on the probe at that CSS point. `down` and `up` press at
   the CURRENT pointer position (no coordinates). Values after `--` work (`mouse move -- 70 60`).
   Replies: move `{"moved":true}`, down `{"down":true}`, up `{"up":true}`, dblclick
   `{"clicked":[70,60],"button":"left","count":2,"changes":{...}}`. A bad button is `success:false`,
   code `command_failed`. A point outside the viewport (99999) is `success:false`, code
   `input_not_delivered`, data `{"missing":["mousemove"]}`. A background session tab DOES update
   `:hover` after `mouse move` (`document.visibilityState` is "visible"). Two down/up pairs are NOT
   a double click (the page got two clicks with detail 1 and no `dblclick` event); `mouse dblclick`
   gives detail 2 and a `dblclick` event. `mouse down right` and `mouse up right` give a
   `contextmenu`. Modifiers were not tested. Browser zoom (Ardia's `zoomIn` command) was NOT
   tested, because it acts on the user's own tab.
3. **Drag** (precondition): the command name and shape, whether it takes two points, refs or both,
   and whether it drags across frames or out of the page.
   Confirmed 2026-12-02 with Ardia 0.7.0: Ardia has `drag <src> <dst>`, but only for selectors or
   refs, not points, so the gate keeps its own sequence (move to the source, `down`, a move through
   the midpoint, a move to the target, `up`). Dragging across frames or out of the page was not
   tested. For a native HTML5 drag (a `draggable` list item to a drop zone): (a) the deepest `:hover`
   element stays `html:1`, so a `:hover` verify of the drop always fails; (b) Ardia answers each
   `mouse move` during the drag with `input_not_delivered` and `{"missing":["mousemove"]}` (exit 1)
   although `dragenter` and `dragover` reach the page; (c) the final `mouse up` answers
   `input_not_delivered` with `{"missing":["mouseup|pointerup"]}` although the drop happened;
   (d) in capture listeners the events are trusted and carry `clientX`, `clientY` equal to the CSS
   point sent: after `mouse move 400 380` the newest event was `dragenter` on the zone at (400, 380),
   `dragover` may lag one move, and a SECOND identical `mouse move` to the same point reliably
   produced `dragover` on the zone at exactly (400, 380). A drag made of pointer events (no
   `dragstart`) behaves like plain moves and the `:hover` verify works. `press Escape` during an
   HTML5 drag answers `input_not_delivered` (`{"missing":["keydown"]}`) and is NOT a reliable
   cancel: in 7 runs it cancelled only twice (when the pointer had entered a second element), and
   when it did not, the release at the neutral point DROPPED there. Later runs (8 of 8 without `Escape`:
   two moves to the source point, then `up`, dropped on the source; 2 of 2 with `Escape` first
   dropped where the pointer was, as no drag events were delivered after it) put the HTML5 release
   on the source. Section 6.6 follows from this.
4. **`hover`** with coordinates, `dblclick`, right click and middle click for refs (only `dblclick`
   appears in the repo, as a flow step verb, `AU/flow_model.rs:426`).
   Confirmed 2026-12-02 with Ardia 0.7.0 for the coordinate forms: a hover at a point is
   `mouse move`, a double click is `mouse dblclick x y`, a right click is `mouse down right` then
   `mouse up right` (or `mouse click x y right`), and the buttons are `left`, `right` and `middle`.
   `get box @eN` answers `{"x":20,"y":20,"width":100,"height":80}` at the top of `data`, in CSS
   pixels of the viewport (equal to `getBoundingClientRect`); an unknown ref is `success:false`, code
   `unknown_ref`. The ref forms of `hover`, `dblclick` and middle click were not tested.
5. **`press` and `keyboard`** (needed for phase 2, not a phase 1 precondition): whether a chord goes to the page only or to the
   browser's own shortcuts (close tab, new tab, devtools, zoom, F-keys); the syntax of modifiers on
   each platform; whether `keyboard type` with a newline presses Enter (the repo says it did not
   submit on 0.7.0, Ardia spec line 641).
6. **Clipboard**: whether Ardia has clipboard commands and whether the page's clipboard is the OS
   clipboard.
7. **Network routing** (`route`, `unroute`): command names, the rule format (pattern, abort, fulfil,
   headers) and whether a route outlives the session.
8. **Window commands** (resize, move, focus, minimize, new window, profile switch beyond
   `windows.switchProfile`) and whether any works on a background window without taking focus.
9. **Dialogs** (alert, confirm, prompt, beforeunload): the command, and whether an unhandled dialog
   blocks the tab.
10. **Storage and cookies**: read and write commands, and whether HttpOnly cookies are readable.
11. **`eval` without `--isolated`** and `cdp` with arbitrary methods: any restriction by Ardia; and
    whether `batch`, `pushstate`, `js`, `script`, `addinitscript` and `removeinitscript`
    (`AU/flow_model.rs:452-453`) are real commands or only names the flow check guards against.
12. **Snapshot**: whether there is an option for cursor-interactive or clickable elements, and
    whether it gives them `eN` refs.
    Confirmed 2026-12-02 with Ardia 0.7.0: `snapshot -i` already lists role-less clickable
    elements with `eN` refs, e.g. `- generic [ref=e1] clickable [cursor:pointer]`,
    `clickable [onclick]` and `clickable [contenteditable]` (refs JSON
    `{"e1":{"name":"","role":"generic"}}`). There is no separate flag. A div with a background image
    and a click handler added by `addEventListener` and no `cursor: pointer` gets NO ref, while
    `CLICKABLE_SCRIPT` finds it, so the `g` refs stay needed.
13. **`ardia call` methods for history, bookmarks, downloads and `tabs.input`**: names, shapes, and
    whether `tabs.input` sends input events that could replace `mouse`.
14. **Downloads**: whether a click that starts a download needs its own command, and where the file
    goes (the Full auto text says downloading runs without asking, `trust.rs:114`; there is no
    download tool today).
15. **The administrative command set reachable through `ardia call`** (new): settings, `apply`,
    `tabs.input`, userscripts, hooks, config, themes and site notes (named by the Ardia skill text,
    not by the repo): method names, parameters, which of them persist, and which run on every page.
    Needed to define the `ardia_admin` tools and their diff cards (phase 5).
16. **Flags** of the commands in section 3 and of any command Ardia may add, and which flags change
    the session, profile, tab or target (needed to decide the `flags` field of 8.5).
17. **Command aliases** (new): whether the CLI accepts `goto`, `visit`, `key`, `evaluate`, `snap`,
    `refresh`, `scrollintoview` and `text` (which `AU/flow_model.rs:404-455` maps), unique-prefix
    abbreviations, or other capitalizations, and whether Ardia has aliases the repo does not list.
18. **Top-level `ardia` subcommands** other than `browse` and `call` (`tabs`, `events`, and any
    other): which exist and which ones need a typed tool, since the shell stays denied.
19. **Error codes** for a missing command (`unknown_command` is the only one seen) and for a point
    outside the page.
    Confirmed 2026-12-02 with Ardia 0.7.0: a point outside the viewport is `input_not_delivered`
    with `data.missing` (`["mousemove"]`); an unknown ref is `unknown_ref`; a bad mouse button is
    `command_failed`. Every failure is `{"success":false,"data":...,"error":...,"code":...}` with
    exit 1.
20. **Frames**: whether Ardia's `cdp` accepts `Page.getFrameTree`, `DOM.getNodeForLocation` and
    `DOM.describeNode` (6.3), and whether the isolated world of `eval --isolated` persists variables
    between calls (it would simplify the optional `MutationObserver`).
    Confirmed 2026-12-02 with Ardia 0.7.0: the isolated world of `eval --isolated` PERSISTS between
    calls of the same session (a global set in one call was read in the next); the drag recorder
    relies on it. The reply is `{"origin":"...","result":"<json string>"}`. Whether `cdp` accepts
    `Page.getFrameTree`, `DOM.getNodeForLocation` and `DOM.describeNode` was NOT verified.
21. **Linux and Windows**: any of the above that differs on those platforms (the Ardia spec section
    1, decision 4, assumes the same CLI; Ardia's platform flags turn off some extras).
