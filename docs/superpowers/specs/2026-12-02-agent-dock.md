# Agent Dock: an always-visible edge dock for the Monos - design

Status: design spec for review, not scheduled. Date: 2026-12-02. Native app only (macOS in phase 1).
Source: planning session 2026-12-02 and the owner's decisions D1 to D10 below, all final. No code.
The owner has also decided open items O2, O3, O4, O8 and O9 (table "Decisions on open items"
below), so no owner decision from O2 to O9 is left open; O1 waits on the spike and O5 to O7 are
tuning and release items (section 19). `file:line` citations are of `main` at
`e4d3365a`; the citations added with the O3 and O4 decisions were re-checked on `main` at
`b13c3be3`. Abbreviations: `GPUI` = `crates/monocode-gpui/src`, `CORE` = `crates/monocode-core/src`, `V` = `vendor/`.

## Inspiration and license

The idea comes from the "agent dock" of [nightly-labs/openbot](https://github.com/nightly-labs/openbot)
(Electron and Solid), read from a shallow clone in `/tmp` for reference only. Its license is
**PolyForm Noncommercial 1.0.0**. This spec and the implementation take **ideas, behavior and
numeric constants only**. No openbot source (TypeScript, CSS, SVG path code) is copied, translated
line by line or vendored, and no file of it enters this repository. Every design below is written
from the owner's decisions and from zptah's own code. Where a number comes from openbot it is
listed in section 9 as a starting value to be tuned on the real dock, not as a requirement.

## Decisions from the owner (2026-12-02)

| # | Decision |
|---|---|
| D1 | The dock is a decorative, always-visible entry point and status board on the screen edge. It replaces nothing. The tray Quick Composer stays exactly as it is. A click on a seat opens the **existing** floating Mono chat panel (`monos/floating.rs`). No new chat UI in the dock. |
| D2 | Seats are exactly the Mono list of the sidebar, in the same order. Every Mono in the roster gets a seat unless it is hidden (a per-Mono switch in the Mono panel, "Sidebar and Agent Dock"); a hidden Mono shows a temporary seat while it waits for the owner or has an unseen failure, and while its dock panel is open. The Chief is first when enabled. No separate seat management. No seat cap and no `+N` button: every seat shows, and the seat column scrolls when it does not fit the work area (O2). |
| D3 | Click a seat: that Mono's floating panel opens, growing out of the seat toward the screen centre. One panel at a time from the dock: another seat switches, the open seat again or Esc closes. The panel stays open when the user clicks elsewhere (as today). The Chief seat opens the Chief chat the same way. Hover: Mono name and a generic one-line status. Right click: small menu "Open in main window", "Hide dock", "Dock settings". No quick actions on the avatar. |
| D4 | Status and badges: idle = still with an occasional blink; working = the existing working animation; waiting for you (question, approval card, session needs input from #148) = slow amber glow ring and "!" badge; failed = red dot; usage limit = dimmed and clock badge; unread replies = count badge; the Chief = count of commands waiting for Send. Priority: waiting > failed > limit > unread. No new sounds or system notifications. Respect macOS "Reduce motion" (no hop, no pulsing ring, static badges only): wire `reduce_motion` to the OS. |
| D5 | macOS only in phase 1: an overlay floating outside the app. On Windows and Linux the setting is hidden. The platform window layer is isolated so Windows and Linux can be added later without touching the UI. Settings > Agent Dock carries the existing `BetaBadge`. |
| D6 | ONE dock at a time. Display: "Follow the main window" (default; the display holding the main zptah window, moving with it and following resize and full screen), "Main display", or "A specific display" from the list. No "all displays". An unplugged chosen display falls back to the main window's display. Edge left or right (default right), inside the work area. Drag along the edge; offset 0..1 saved per display, recognized again by bounds when a display returns with a new id. Size 70 to 140 percent (default 100). Auto-hide and edge strip are phase 2 (on macOS a tucked dock never shows a strip: it slides fully off screen, its window is ordered out at the end of the slide, and it comes back when the pointer rests at its edge, 10.7; the strip stays on Windows and Linux until phase 3). Toggle: "Show/Hide Agent Dock" in the tray menu next to Quick Composer; no new hotkey. Shown on all Spaces like the floating panel; hides while another app is full screen (setting) and returns after. |
| D7 | Phase 1 animation with GPUI springs (openbot constants as reference): seat appear (WOBBLY 210/13) and disappear (scale to 0); reorder slides seats with a spring; hover scale 1.06, press 0.92, 160 ms; the panel grows out of the seat (open 190/19, close 280/33), content fades in after 86 percent progress; drag follows the pointer with a light spring on release; avatars: existing working animation, idle blink, waiting glow. Dropped (not possible in GPUI): blur, goo, mask fade. Phase 2: the "neck" between panel and seat (canvas), stretch with drag velocity, tuck for auto-hide, a straight edge strip bar. |
| D8 | Settings > Agent Dock (Beta): Show Agent Dock (default OFF after updating), Display, Edge, Size slider 70 to 140, "Hide when an app is full screen" (default ON, only if the spike shows it can be detected), "Hide from screen sharing and screenshots" (default OFF, only if the spike shows it works), Reset position, and a line saying seats follow the sidebar's Mono list, with a link to manage Monos. There is no seat cap (O2). |
| D9 | Privacy: hover shows only the Mono name and a generic status ("Working", "Waiting for you", "Error", "Usage limit reached"), never a task title, question text or error text. The capture exclusion applies to the dock only; the existing floating panel is unchanged. |
| D10 | Performance, spike, phases, tests as in sections 11 to 15. No frames when nothing animates; no window when the dock is off. Phase 0 spike must pass first. |

D3 and D7 ("grows out of the seat", open 190/19, close 280/33) are realized by the shape of
section 8.2 (decision O9); section 9 uses the same springs. The "content after 86 percent" of D7 was
replaced on 2026-12-02 by 40 to 85 percent, and on 2026-12-05, when the owner asked for openbot's look and
feel, put back: the content arrives between 86 and 100 percent (8.2), over a body that is already nearly
the panel, so no empty box shows.

## Decisions on open items (2026-12-02)

| # | Decision | Where |
|---|---|---|
| O2 | Seats are every Mono in `Roster.monos`, in roster order, plus the Chief. A per-Mono `hidden` flag (switch "Hide from sidebar and dock" in the Mono panel, "Sidebar and Agent Dock") hides a Mono from the rail and the dock; the hidden Mono still gets a temporary seat while it waits or has an unseen failure. The dock has a maximum height, the height of the panel that opens for a Mono (560, not scaled) and at most the work area of its screen; when the seats do not fit, the seat column scrolls (as openbot's dock does). This replaces the fixed 12-seat cap and the `+N` button that D2 and D8 first had; D2 and D8 now say so. | 6.1, 6.1.1, 7.2, 12 |
| O3 | A red "failed" dot ships in phase 1, so the user sees which Mono is in error. "Failed" is defined in 6.2.1 from existing code paths. | 6.2, 6.2.1 |
| O4 | Esc while a dock-opened panel is shown **always** closes that panel, also while the Mono is running. Closing never stops or cancels the turn. An Esc already handled inside the panel (popover, autocomplete) does not also close it. | 8.3 |
| O8 | The dock has **no VoiceOver support and no arrow-key navigation**, in any phase. Keyboard access to Monos stays the existing per-Mono hotkeys. | 2, 6.3, 19 |
| O9 | The panel really grows out of the seat. The ghost frame is the phase 1 design. Fade and translate is only the reduced-motion path, and the fallback if the spike shows the ghost frame too costly; in that case work stops and the owner is asked first. | 8.2, 9, 14, 15 |

## 1. Goals

1. A small, always-visible column of Mono avatars on one screen edge that shows at a glance who
   works, who waits for the owner and who failed, from any app, on any Space.
2. One click from the dock to the existing Mono floating chat, with no new chat surface.
3. Zero cost when idle: no window when off, no frames when nothing animates (D10).
4. A platform window layer isolated behind one trait, so Windows and Linux (phase 3) add an
   implementation and do not touch the dock's state, view or tests.
5. Logic that is testable on Linux CI without timing.

## 2. Non-goals

- Replacing or changing the Quick Composer, its tray item or its hotkey (D1, out of scope).
- A new chat UI, quick actions on the avatar, approvals or answers inside the dock (D3).
- Separate seat management, per-seat visibility, reordering from the dock (D2).
- Custom or user-made avatars (postponed by the owner).
- A dock on the web companion.
- Several docks, an "all displays" option (D6).
- New sounds or system notifications from the dock (D4).
- Windows and Linux in phase 1 and 2; auto-hide, edge strip, neck and drag stretch in phase 1.
- Blur, goo and mask fades (not possible in GPUI, D7).
- VoiceOver support and arrow-key navigation inside the dock (O8). The per-Mono hotkeys stay.

## 3. What exists today (verified on main)

### 3.1 Tray, hotkey and the Quick Composer

- The tray icon is an `NSStatusItem` (`GPUI/monos/status.rs:49`, created at `:55` with
  `statusItemWithLength`, removed in `Drop` at `:133`). Its menu lists the Monos, a separator, the
  "Quick Composer" item with id `composer` (`status.rs:119-125`) and "Quit zptah". This is the place
  for the "Show/Hide Agent Dock" item. Menu items call one `run` closure with an id string.
- The tray handler is in `GPUI/monos/mod.rs:537`: id `composer` defers into the parent window and
  calls `mono_quick_compose` (`GPUI/shell/monos.rs:62-64`), which calls `show_quick_composer`
  (`GPUI/shell/quick_composer.rs:66`). Ids `quit`, the Chief id and a Mono id are handled just above
  and below (`mod.rs:531-557`).
- The hotkey default is `cmd-shift-space`, read from the keybinding "App: Quick Composer" and
  registered through `global_hotkey::Registration` on macOS (`GPUI/quick_composer.rs:150-173`).
- The composer window (`GPUI/shell/quick_composer.rs:28-141`): `WindowKind::PopUp` (`:103`),
  `titlebar: None`, `display_id` of `cx.primary_display()` (`:80`, `:102`), background
  `theme::window_backdrop(true)` (`:107`), and `traffic_lights::floating_panel(window, false)`
  (`:113`).
- `window_backdrop(true)` is `Blurred` only on glass platforms and `Opaque` otherwise
  (`GPUI/theme.rs:211-217`). The dock needs `Transparent`, which is a different value of the same
  enum (`V/gpui-pre/src/platform.rs:2795-2806`).

### 3.2 How GPUI makes a pop-up on macOS

- `WindowKind::PopUp` gets the `NonactivatingPanel` style (`V/gpui-pre-macos/src/window.rs:95`,
  applied at `:1309-1310`), level `NSPopUpWindowLevel = 101` (`:103`, set at `:1530`) and collection
  behavior `CanJoinAllSpaces | FullScreenAuxiliary` (`:1536-1537`). Mouse tracking is added at
  `:1528`.
- The app then overrides some of it: `traffic_lights::floating_panel`
  (`GPUI/traffic_lights.rs:117-143`) hides the window buttons, sets level `STATUS_LEVEL = 25`
  (`:122`, `:138`) and the collection behavior `CanJoinAllSpaces | FullScreenAuxiliary |
  IgnoresCycle`. So the effective level of today's panels is 25, not 101.
- A pop-up is made key without activating the app with `window.activate_window()`
  (`GPUI/quick_composer.rs:525`, `GPUI/monos/floating.rs:671`).
- The app reaches the `NSWindow` through the window's raw AppKit handle (`ns_window`,
  `GPUI/traffic_lights.rs:87-95`, private to that module). Anything `floating_panel` does, the dock
  can do from the app, with no GPUI change.
- macOS `set_background_appearance` for a non-opaque window sets `setOpaque(NO)` and a background
  color with alpha `0.0001`, not clear (`V/gpui-pre-macos/src/window.rs:2220-2236`).

### 3.3 The floating Mono chat panel

- `GPUI/monos/floating.rs`: `WIDTH 440`, `HEIGHT 560`, `MARGIN 12` (`:8-10`); the `Floating` view
  holds `owner: Entity<Monos>`, `selected`, `shown`, `focused` (`:11-19`).
- `open_floating(id, cx)` (`:634`) reuses a hidden panel or opens a new `PopUp` (`:700`, app id
  `app.zptah.desktop.mono-chat` at `:704`). Several panels can be shown at once; each further one
  steps down and left by 28 px (`:677-697`).
- Its position is fixed: top right of the **primary** display's visible bounds
  (`:677-691`). There is no parameter to place it elsewhere.
- Esc in the panel calls `this.stop(cx)` (`:452-454`): it **stops a running turn**; it does not
  close the panel. `Floating::stop` (`:410-414`) calls `Conversation::stop_if_busy`
  (`GPUI/conversation.rs:3260-3267`), which first cancels a pending "edit last turn" and otherwise
  stops a busy turn. This root listener is the only Esc-to-stop path in a panel window: the app's
  `Session: Stop` (Esc, `GPUI/settings/pages/keybindings.rs:202`) is the shell's `DismissMenu`
  action, bound to `escape` in the `Workspace` key context (`GPUI/shell.rs:277`, `:295`) and handled
  at `shell.rs:10167-10169`. The panel's tree sets no key context (`floating.rs` has no
  `key_context`) and is not under the shell's root, so that binding never dispatches in a panel.
  Inside the panel, Escape is consumed by the completion menu (`Dismiss`, context `Completion`,
  `GPUI/composer_completion.rs:58`), the code editor's completion (`GPUI/input.rs:145`), popovers
  (`Cancel`, `GPUI/popover.rs:852`) and the focused browser card (`GPUI/conversation/browser_cards.rs:371`).
- A shown panel owns that Mono's chat; a chat is never drawn in two windows (`:584-587`,
  `floating_shows`). `hide_floating` (`:607`) hides it.
- The Chief opens the same way: tray id equals `CHIEF_ID` calls `open_floating`
  (`GPUI/monos/mod.rs:533-536`); `open_chief_panel` is `GPUI/monos/chief_ui.rs:412`, and
  `CHIEF_ID` is `chief_ui.rs:12`.

### 3.4 Monos, order and visibility

- The Mono list is `Roster.monos` in the `mono-roster` setting (`CORE/mono.rs:376-395`,
  `Roster::load` reads it at `:397-398`, `save` at `:430-435`). `Roster::reorder(ids)` is
  `:464`. The Chief is `Roster.chief`, kept apart from `monos` (`:381-385`).
- The sidebar rail (`GPUI/monos/mod.rs:1886`, `rail_impl`) draws the roster **in roster order**
  (`:1897-1902`), with the Chief entry first (`chief_rail_entry`, `chief_ui.rs:422`). It lists
  every Mono, or only the Monos that work on one project in the inset layout
  (`.filter(|m| project... works_on(p))`, `mod.rs:1900`, `works_on` `CORE/mono.rs:279`). The whole
  rail is empty when `prefs.monos` is off (`mod.rs:1893`).
- **A per-Mono `hidden` flag exists** (added for contradiction C3): `Mono.hidden` in `CORE/mono.rs`,
  saved with the Mono. The rail and the floating rail skip hidden Monos.

### 3.5 Avatars and the animation clock

- Avatars are 8 by 8 pixel-grid sprites in `GPUI/monos/sprites.json` (10 sprites, each with `rest`,
  `talk` and `eyes`), drawn by one `canvas` in `GPUI/monos/avatar.rs:47-189` on a 16-unit grid.
- Only `"working"` animates (`avatar.rs:53-56`): it leases the shared clock at `Rate::Half`
  (`pulse.rs:41-48`, about 15 fps). The talk/rest swap is `floor(t*3) % 2` (about 333 ms); the hop is
  `-|sin(9t)| * 0.9` (`avatar.rs:62-66`); the blink fires only when `animate` and `(t + index*0.37) %
  5.2 > 5.05` (about 150 ms every 5.2 s, `avatar.rs:134-136`).
- An idle or `needs-you` avatar holds no lease (`avatar.rs:53-55`, doc at `:44-46`), so a roster of
  idle avatars costs no frames. `needs-you` draws a small yellow "!" badge on the canvas
  (`avatar.rs:178-185`).
- `pulse.rs` is one shared clock (`TICK` 33 ms, `pulse.rs:28`). It slows loops 8 times when no
  window is visible (`BACKGROUND_STRIDE`, `:30`) and 2 times for a visible window that is not active
  (`INACTIVE_STRIDE`, `:33`), using `window.is_visible()` and `is_window_active()`
  (`pulse.rs:221-228`, `:273-294`). It returns `false` under `reduce_motion` (`pulse.rs:123`).
- The status string of a Mono comes from `Conversation::mono_status`
  (`GPUI/conversation/mono.rs:698-706`): `"needs-you"` if `needs_approval()` **or**
  `settings.usage_limit.is_some()`, else `"working"` if responding, else `"idle"`.
  `needs_approval()` is approvals, questions or a browser needing attention
  (`GPUI/conversation.rs:471-473`). There is no "failed" value. See C5.
- Unread replies: the rail counts assistant rows past `mono.seen_rows`, and counts 0 for the open
  Mono (`GPUI/monos/mod.rs:1995-2016`, `seen_rows` written at `:1693`, `:1758`).
- Sessions a Mono started that wait for input (#148): `Monos::launched_inputs` and
  `check_waiting_inputs` (`GPUI/monos/needs_input.rs:12`, `:52`), reading
  `Conversation::mono_pending_input` (`GPUI/conversation/question_api.rs:84`). `launched_inputs` is
  private to the module.
- Chief commands waiting for Send: `Monos::chief_open_count` counts proposals with `is_open()`
  (`GPUI/monos/chief_commands.rs:102-108`); state `AwaitingOwner` is `CORE/mono/chief.rs:434`.

### 3.6 GPUI vendor facts

- Transparent windows: `WindowBackgroundAppearance::Transparent` exists
  (`V/gpui-pre/src/platform.rs:2805-2806`) and macOS honors it (see 3.2).
- Click-through by region exists only on Wayland: `Window::set_input_region`
  (`V/gpui-pre/src/window.rs:2574`) delegates to `PlatformWindow::set_input_region`, a no-op by
  default (`V/gpui-pre/src/platform.rs:1336`) implemented in
  `V/gpui-pre-linux/src/linux/wayland/window.rs:2134`. macOS does not implement it.
- Displays: `App::displays()` (`V/gpui-pre/src/app.rs:1567`), `primary_display()` (`:1572`),
  `find_display(id)` (`:1589`). **A display add/remove/change event exists**:
  `App::observe_displays` (`:1677`) with `DisplayEvent::{Added, Removed, Changed}`
  (`V/gpui-pre/src/platform.rs:126-139`, `DisplayChanges` `:144-149`), fed on macOS by the screen
  parameters callback (`V/gpui-pre-macos/src/platform.rs:1415-1431`). A `PlatformDisplay` has a
  persistable `uuid()` (`V/gpui-pre/src/platform.rs:611-613`, macOS `display.rs:88`), `bounds()` and
  `visible_bounds()`, which on macOS excludes the menu bar and Dock (`display.rs:130-144`). See C1
  and C2.
- Springs: `SpringConfig::new(stiffness, damping, mass)` (`V/gpui-pre/src/spring.rs:13-31`) and
  `with_spring(id, SpringAnimation, animator)` (`V/gpui-pre/src/elements/animation.rs:124-155`);
  element ids keep position and velocity across target changes.
- Transforms: only `Svg` has `Transformation { scale, translate, rotate }`
  (`V/gpui-pre/src/elements/svg.rs:214-219`, `with_transformation` `:66`); a `div` has no scale.
- Reduced motion: `App::reduce_motion()` and `set_reduce_motion()` exist
  (`V/gpui-pre/src/app.rs:1293-1301`) and are honored by `with_animation`/springs
  (`V/gpui-pre/src/elements/animation.rs:301`, `:407`) and by `pulse`. **Nothing outside tests ever
  calls `set_reduce_motion`**: every call site in `GPUI` is inside a `#[cfg(test)]` module, and
  `V/gpui-pre-macos` has none. See C2.
- Window and display of the main window: `Window::display(cx)` (`V/gpui-pre/src/window.rs:3135`),
  `is_fullscreen()` (`:2955`); resize and move callbacks `on_resize`, `on_moved`
  (`V/gpui-pre/src/platform.rs:1265-1266`). The main window handle is `Monos.parent_window`
  (`GPUI/monos/mod.rs:201`, set `:416`).
- Preferences: one `Preferences` struct, `#[derive(... Serialize, Deserialize)]` with a default
  (`GPUI/settings/preferences.rs:20-21`); a field missing from saved data takes its default, which
  is what makes "default OFF after updating" automatic. Quick Composer's toggle is
  `quick_composer: bool` (`:33`, default `true` at `:158`), shown at
  `GPUI/settings/pages/general.rs:111-119`. The Monos settings page is `settings/pages/monos.rs`
  (`pages/mod.rs:61`). The settings page title takes a `beta` flag that draws
  `beta_badge("settings-title")` (`GPUI/settings/widgets.rs:35-45`); the component is
  `GPUI/beta_badge.rs:12-29`.

### 3.7 Contradictions between the decisions and the code

These are findings, each with the proposed resolution in the section named. None changes an owner
decision. C3 (O2), C5 (O3) and C4 (O4) needed the owner and are now decided (table "Decisions on
open items"). The rest (C1, C2, C6 to C10) are resolved in this spec and need no owner input.

- **C1. Display changes need no polling.** The research said GPUI has no display add/remove event. It
  has one (`observe_displays`, 3.6). The dock subscribes to it; a slow poll of `cx.displays()` is
  only a safety net. Also `PlatformDisplay::uuid()` is a stable id, so per-display offsets key by
  uuid first and by bounds second (section 7.4).
- **C2. `reduce_motion` exists but is never fed by the OS.** The work is not a new GPUI concept; it
  is one OS read plus one observer that calls `set_reduce_motion` (section 10.2). It also benefits
  every other animation in the app, so it is a separate, small, reviewed change.
- **C3. "Hidden in the sidebar" has no data.** The rail has no per-Mono hidden flag. The only
  filters are the project filter of the inset layout and the global `prefs.monos` switch (3.4).
  Decided (O2, section 6.1): the dock's seat list is `Roster.monos` in roster order (the rail's
  "every Mono" view), plus the Chief, except a hidden Mono (`Mono.hidden`, switch in the Mono panel under "Sidebar and Agent Dock"), which has a temporary seat only while it waits, has an unseen failure, or its dock panel is open; the dock hides entirely while
  `prefs.monos` is off; the project filter does not apply because the dock is not project-scoped.
  The dock follows the hide flag through the same function (`build_presentation`).
- **C4. The floating panel's Esc stops a turn, and the panel has fixed placement.** D3 says Esc
  closes the open dock panel and the panel grows out of the seat. Today Esc means "stop the running
  turn" (3.3) and `open_floating` always places at the top right of the primary display. Section 8
  adds a placement parameter to `open_floating` and gives the dock a close path that does not change
  Esc for a panel opened any other way. Decided (O4): a panel opened from the dock always closes on
  Esc, also while a turn runs, and the close never stops the turn (section 8.3).
- **C5. The status model has no "failed" and merges waiting with the usage limit.** `mono_status`
  returns `"needs-you"` for both approvals/questions and `usage_limit` (3.5), and has no failed
  value. D4 needs five distinct states. The dock derives its own state from the same fields
  (section 6.2), and does not change `mono_status`, which the rail and the avatar still use.
  "Failed" has no status value, but the facts it needs already exist (a turn's final status, the
  Mono's requeued outbox error, the launched-session card state); decided (O3), section 6.2.1
  defines it from them.
- **C6. Idle blink is not free today.** The avatar blinks only while `animate` (3.5). D4 wants an
  occasional blink at idle, and D10 wants near 0 CPU. Resolution (section 11.2): the blink is a
  one-shot timer, not a lease: one short burst of frames (about 150 ms) every 5.2 s per dock, not a
  running clock. Idle-blink is also cut in the occluded, screen-off and reduced-motion cases.
- **C7. The panel level.** The research says the pop-up sits at `NSPopUpWindowLevel`. GPUI sets
  that (101), but `floating_panel` lowers it to the status level (25) for every app panel and for the
  Quick Composer. If the dock were also at 25, a click on the dock could order it above a panel.
  Resolution (sections 8.3 and 10.1): the dock sits at level 24, one below, so it is always under
  every panel and under the Quick Composer without touching either, and the panel is also ordered
  front after each dock click. Level 24 is also `NSMainMenuWindowLevel`; the dock stays inside the
  work area, which excludes the menu bar, and the spike confirms nothing else changes.
- **C8. The pulse clock is global over all windows.** `pulse::tick` slows loops by whether *any*
  window is visible and whether *any* window is active (`GPUI/pulse.rs:220-229`, `app_visible`
  `:291-297`, `app_active` `:273-278`, `window_inactive` `:281-288`). An always-visible dock would make
  `app_visible` true for ever, so the rail's and the spinners' 8 times slowdown while the main window
  is hidden (`BACKGROUND_STRIDE`, `:30`) would drop to 2 times: a CPU regression for the whole app,
  against D10. Resolution: section 11.1, the dock window is excluded from both predicates.
- **C9. Every GPUI window can become key.** The macOS window class answers `canBecomeKeyWindow`
  with `YES` for every window (`V/gpui-pre-macos/src/window.rs:438-441`, `yes` at `:2872-2874`), so
  "the dock is never key" has no mechanism today: a click on a seat would make the dock key and take
  key from the panel being typed in. Resolution: sections 5.1, 10.1, 14 (item 2) and 16, a
  `can_become_key` window flag.
- **C10. `open_floating` does not know which panel is the dock's.** It brings back the panel already
  on that Mono, else the first hidden panel (`GPUI/monos/floating.rs:640-660`). A second seat click
  would open a second panel, and a Mono already open from the tray would be pulled to the seat.
  Resolution: section 8.3, `Monos.dock_panel`.

## 4. Concept

```
 screen edge (right)                         display work area
                                  +---------------------------------+
                                  |                      [seat Chief]|
        floating Mono panel  <----|  grows out of the    [seat Mono ]|
        (existing, moved)         |  clicked seat        [seat Mono ]|
                                  |                      [seat Mono ]|
                                  |                      (scrolls)   |
                                  +---------------------------------+
```

The dock is one transparent, non-activating window per app, as tall as its seats up to the height
of the panel (560) and at most the work area (beyond that the seat column scrolls, 6.1.1), pinned to the
chosen edge of the chosen display's work area. Each seat is a circle with the Mono's avatar and
badges. The panel's growth is drawn by a separate ghost window
(section 8.2), so the dock window never needs to be wider than its seats. It never takes focus from another app.

## 5. Module layout

New directory `GPUI/agent_dock/` (registered in `main.rs` with the other modules). The platform
layer is the only part with `cfg(target_os)`.

| File | Contents | Linux-testable |
|---|---|---|
| `mod.rs` | `AgentDock` controller entity, wiring, `DockAction` | partly |
| `model.rs` | `SeatInput`, `Seat`, `DockPresentation`, `build_presentation` (sections 6.1, 6.2) | yes |
| `status.rs` | `DockState`, `Badge`, `state_of(flags)`, priority table, generic hover text | yes |
| `placement.rs` | pure geometry: dock rect, offset to y, clamp, panel anchor and growth direction | yes |
| `displays.rs` | `DisplayChoice`, `DisplayInfo`, `resolve_display`, per-display offsets matching | yes |
| `motion.rs` | spring constants, `Reduced` policy, blink timer schedule | yes (pure parts) |
| `settings.rs` | `DockPrefs` view of `Preferences`, defaults, `Reset position` | yes |
| `view.rs` | the GPUI view: seats, glow ring, badges, the scrolling seat column (6.1.1); the hover card and context menu content (shown per 10.6) | via GPUI tests |
| `scroll.rs` | pure scroll math: content height, clamp, keep-in-view target, fade edges (6.1.1) | yes |
| `platform/mod.rs` | `trait DockWindowPlatform` (below) and `fn platform() -> Box<dyn ...>` | n/a |
| `platform/macos.rs` | AppKit implementation (objc2), phase 0 verdicts decide its body | macOS only |
| `platform/stub.rs` | non-macOS: `supported() == false`, every method a no-op | yes |

Other files touched: `settings/preferences.rs` (fields), `settings/pages/agent_dock.rs` (new page,
registered in `settings/pages/mod.rs`), `monos/status.rs` and `monos/mod.rs` (tray item and id),
`monos/floating.rs` (placement and close path, section 8), `shell/` (own the controller; reached
from `shell/monos.rs`).

### 5.1 The platform trait

```rust
pub(crate) trait DockWindowPlatform {
    /// False on platforms without an implementation; the setting is hidden.
    fn supported(&self) -> bool;
    /// Applies panel style, level, Spaces behavior and click-through policy.
    fn configure(&self, window: &Window, options: DockWindowOptions);
    /// The dock window can never become the key window (C9). Applied at creation through the
    /// window options (vendor flag, section 16); on a platform or build without the flag, the
    /// implementation falls back to handing key back to the open panel after every dock click.
    fn never_key(&self, window: &Window) -> bool;
    /// Pointer policy: which window rects accept clicks. The implementation
    /// picks the mechanism that the spike (section 14, item 1) selects.
    fn set_hit_regions(&self, window: &Window, rects: &[Bounds<Pixels>]);
    /// Hides the dock from capture and sharing (item 5). Returns whether it took effect.
    fn set_capture_hidden(&self, window: &Window, hidden: bool) -> bool;
    /// Whether another application's window covers a whole display (item 4).
    fn other_app_fullscreen(&self, display: DisplayId) -> Option<bool>;
    /// The OS "Reduce motion" setting, read now.
    fn reduce_motion(&self) -> bool;
    /// Calls `on_change` with the new value whenever the OS setting changes. The returned
    /// subscription ends the observation when dropped.
    fn observe_reduce_motion(&self, on_change: Box<dyn FnMut(bool)>) -> Subscription;
}
```

`DockWindowOptions` carries the level (24, C7), the Spaces behavior, the `can_become_key = false`
flag and the capture flag. Windows and Linux
(phase 3) add a `platform/windows.rs` and `platform/linux.rs` and nothing else changes: the view,
the model and the tests only see the trait.

### 5.2 From the dock to the app: direct entities, no IPC

The dock lives in the same process as `Monos`; there is no IPC layer like openbot's. The controller
holds a `WeakEntity<Monos>` (as `Floating` holds `Entity<Monos>`, `floating.rs:12`) and observes it
(`cx.observe`, `floating.rs:718`) to rebuild the presentation. The view emits actions, and the
controller applies them:

```rust
pub(crate) enum DockAction {
    OpenPanel(SeatId),        // click a seat (opens or switches)
    ClosePanel,               // click the open seat again, or Esc
    OpenMainWindow(Option<SeatId>), // right click item
    HideDock,                 // right click item (also sets the preference off)
    OpenDockSettings,         // right click item
    ManageMonos,              // the link in settings
    Moved { display: DisplayKey, offset: f32 }, // drag end
}
pub(crate) enum SeatId { Chief, Mono(String) }
```

`OpenPanel(Mono(id))` calls `Monos::open_floating` (with the placement of section 8);
`OpenPanel(Chief)` calls `open_chief_panel_at` (section 8.3), which keeps the side effects of
`open_chief_panel` (`chief_ui.rs:412-417`);
`OpenMainWindow` defers into the parent window as the tray's `composer` arm does (`mod.rs:537-549`).

## 6. State and presentation

### 6.1 Seat list

`build_presentation(inputs: &[SeatInput], chief: Option<SeatInput>) -> DockPresentation`
is a pure function. `SeatInput` is plain data (id, name, mascot, color, and the flags of 6.2), filled
by the controller from `Roster` and the live conversations. Rules:

1. Seats are `chief` (if the Chief is on), then every Mono of `Roster.monos` in order (O2). There
   is no seat cap. A hidden Mono (`Mono.hidden`) has a seat only while it needs the owner (waiting or failed and unseen) or its dock panel is open.
2. The window is never taller than the panel (560) or the work area of its display (7.2). When the seats do not fit,
   the seat column scrolls inside the window (6.1.1). There is no `+N` button.
3. Nothing shows while `prefs.monos` is off (C3), or when there are no seats (see 6.3 for what
   the user is told).
4. When the order of `Roster.monos` changes, the presentation changes order and the view animates
   the move (section 9).

### 6.1.1 Scrolling the seat column (O2)

The dock's maximum height is the panel's height (560, not scaled by the size setting), and at most the height of its display's work area (`visible_bounds()`, 7.2). When `seats * slot` (scaled) exceeds it, the window takes the maximum
height and the seat column scrolls inside it. Behavior, all within the dock view:

- **Input.** Mouse wheel and trackpad scroll the column vertically (GPUI `on_scroll_wheel`, pixel
  deltas from a trackpad, line deltas from a wheel converted to one slot per line). Trackpad
  momentum is applied as the OS delivers it; the column clamps at both ends, with no rubber band in
  phase 1. Horizontal deltas are ignored. Scrolling never moves the dock along the edge (that is the
  drag of 7.3) and never opens a seat. A scroll gesture requires no key focus (the dock is never
  key, C9); the spike confirms that scroll events reach a never-key, non-activating window while
  another app is frontmost (item 1).
- **Indicator.** No scroll bar. The cut edge fades: a gradient of about half a slot at the top
  when content is hidden above, and at the bottom when content is hidden below, each drawn only
  while there is hidden content on that side (`scroll.rs` returns which fades show). A seat under
  a fade still takes clicks. Under `reduce_motion` the fades are drawn the same way (they are not
  motion).
- **Keep in view.** The seat whose panel is open (`dock_panel` showing it, or any panel showing that
  Mono, 8.3) is kept fully visible: when it is opened, when the roster changes order, when seats are
  added or removed above it, and when the work area shrinks. Keeping in view scrolls by the smallest
  amount that makes the whole slot visible, with the reorder spring (no jump unless
  `reduce_motion`). A seat that changes to `waiting` or `failed` while hidden is **not** scrolled into
  view (the user's scroll position wins); instead the fade on that side tints amber (waiting) or red
  (failed) so the user knows a hidden seat needs them. The tint follows the highest priority hidden
  state on that side.
- **Persistence.** The scroll offset is kept in memory only; at launch the column starts at the top.
  A resize of the work area or a size change keeps the same first visible seat where possible.
- **Hit regions.** The click-through regions of 10.3 are the visible seats and the fades, never the
  hidden part of the column.
- **Pure parts.** `scroll.rs` holds `clamp(offset, content, viewport)`,
  `keep_in_view(offset, slot_rect, viewport) -> offset`, `fades(offset, content, viewport) -> (top,
  bottom)` and `hidden_tint(seats, offset, viewport) -> (Option<DockState>, Option<DockState>)`. The
  view only applies their results.

### 6.2 Status and badge

The dock reads these per Mono, from the live `Conversation` where one exists:

| Flag | Source today |
|---|---|
| `waiting` | `needs_approval()` (`conversation.rs:471`) or a Mono-started session needing input (`question_api.rs:84`, `needs_input.rs:12`) |
| `failed` | derived per 6.2.1 (O3): the last turn's final status, the Mono's outbox error, a failed report post, a failed launched session |
| `limit` | `settings.usage_limit.is_some()` (`conversation/mono.rs:699`) |
| `working` | `responding()` (`conversation.rs:474`) |
| `unread` | rail's count past `seen_rows` (`mod.rs:1995-2016`); 0 for the open Mono |

`DockState` and its badge, by the priority of D4 (waiting > failed > limit > unread):

| State | Avatar | Badge | Hover text (D9) |
|---|---|---|---|
| waiting | amber glow ring, still | "!" | Waiting for you |
| failed | still | red dot | Error |
| limit | dimmed | clock | Usage limit reached |
| unread | per working or idle | count (99+ cap) | (working or idle text) |
| working | existing working animation | none | Working |
| idle | still, occasional blink | none | (none, name only) |

`working` is an animation, not a badge, and combines with a lower-priority badge: a working Mono
with 2 unread replies shows the animation and the "2". A waiting Mono shows the ring and "!" and no
count. The Chief's badge is the count of commands waiting for Send (`chief_open_count`) and its
state is `waiting` while that count is above zero. Hover text is one of the four generic strings
plus the Mono name, **built from the state only**; the model has no field that could carry a task
title, question or error text into the view.

### 6.2.1 What "failed" means (O3)

Mono has no failed status today (`mono_status`, `GPUI/conversation/mono.rs:698-706`). The facts
needed are already produced; verified on `main` at `b13c3be3`:

- **A turn ended with an error.** When a provider run returns an error and was not cancelled, the
  worker appends an `error` row to the transcript and sends the error text as the final status
  (`GPUI/runtime.rs:1162-1178`); a successful run sends `"Ready"` (`runtime.rs:990-991`,
  `:1183-1192`). A storage failure after a good run sends `"Saving failed: ..."` (`:1192`). The view
  sets `status = update.status` (`GPUI/conversation.rs:1793`) and handles `finished`
  (`:1815-1879`). `Conversation::external_outcome` (`GPUI/conversation/composer_features.rs:355-363`)
  already turns this into `ok = status == "Ready"`, and a user stop yields a status starting with
  `"Stopped"`. A harness crash or a provider that exits non-zero comes back the same way (the run's
  `result` is an `Err`), so it needs no separate source.
- **The Mono's own message failed.** At the end of a Mono turn, `Monos` reads `external_outcome`
  and, when `!ok && !stopped`, requeues the sent message with `error` set
  (`GPUI/monos/mod.rs:1695-1716`, `report_error` at `:2385`).
- **A report could not be posted into the Mono's chat.** `mono_post` failing sets `Monos.error` and
  adds the id to `failed_reports` (`GPUI/monos/mod.rs:1615-1619`).
- **A session the Mono started failed.** The launched-session card computes `"failed"` for a
  launch whose session is idle, has messages and ended `!ok` and not stopped
  (`launched_state`, `GPUI/monos/cards.rs:371-385`). The Mono is told through its completion
  report; the dock shows it on the Mono's seat as well.

Definition. A seat is `failed` when, since the user last looked at that Mono, one of these happened:
(a) the Mono's own last finished turn has `ok == false` and a status not starting with `"Stopped"`;
(b) its outbox holds a message with `error` set (`mod.rs:1708`, `:1712`); (c) its id is in
`failed_reports`; (d) a non-dismissed launch of it is `"failed"` per `launched_state`. A user stop
is never a failure. **The usage limit is not "failed"**: it has its own `limit` state and clock badge
(D4), so a turn that ended on a usage limit (`settings.usage_limit` set, `conversation.rs:1827-1829`)
shows `limit`, not `failed`. A Mono that is `working` again after an error is not failed (the new
turn is in progress); if that turn also fails, the dot comes back.

Where it lives. The dock does not add a status string and does not change `mono_status`. The
controller computes a `failed: bool` per seat from the sources above when it rebuilds the
presentation (it already observes `Monos`, 5.2), and a small in-memory acknowledgment in `Monos`,
`failed_seen: RefCell<Failures>` (a map of `FailureMark` per Mono, plus the report counters). `FailureMark` holds, at the moment the user looked:
`turns_done` (a), `outbox_errors` (b, the ids of the outbox messages with an error),
`report_failures` (c, the failure counter of that Mono's reports) and `failed_launches` (d, the
failed launch ids). The facts carry the same sets and a counter that only grows (in memory only: when the roster loads, the controller initialises the counter to 1 for every Mono
and the Chief present in `failed_reports`, so a report that failed before the relaunch still shows
the dot and the first real failure after acknowledging it, counter 2, shows it again), and one call,
`refresh(&mut mark, &facts) -> bool`, prunes the ids that no longer hold (and resets the mark's
`report_failures` to 0 while no report is failed) and returns the verdict, so
the call order cannot be wrong. The seat is failed when (a) `turns_done` is above the mark's, (b) an
outbox error id is not in the mark, (c) a report is failed and `report_failures` is above the mark's,
or (d) a failed launch id is not in the mark. `launched_state` is made `pub(super)`
(or a `launched_failed(mono, cx) -> bool` helper is added next to it in `cards.rs`) so the dock does
not duplicate the rule. For the Chief seat the same rule (a) to (c) applies to the Chief chat.

When it clears.
- The user opens that Mono's panel (from the dock, the tray or the hotkey) or opens the Mono in the
  main window: `failed_seen` records the current mark (all of (a) to (d) at once), and the dot clears.
- The next successful turn of that Mono (`ok == true`): the dot clears for (a). (b) clears when the
  outbox error is cleared or the message is sent, (c) when the report posts, (d) when the launch is
  dismissed or its session later ends `ok`.
- A newer failure after the acknowledgment shows the dot again, also while an older one of the same
  source still holds: a higher `turns_done` (a), a new outbox message id with an error (b), a higher
  `report_failures` (c), or a new failed launch id (d).
- Not persisted: after a relaunch the dot shows again only if a source still holds (an outbox error
  and `failed_reports` survive in the roster; a turn's final status does not).

Priority and look. As D4: waiting > failed > limit > unread. A failed seat shows a still avatar and
a red dot at the badge position; `working` still animates on top of it only while a new turn runs
(then the seat is not failed, see above). The hover text is the generic "Error" (D9); never the
error text.
The red dot has a 1 px contrasting ring so it is distinct from the amber "!" without color alone,
and its `debug_selector` is `dock-badge-failed`.

### 6.3 Keyboard, strings and edge cases

- **No VoiceOver, no arrow keys (O8).** The dock exposes no accessibility roles, labels or actions
  and has no keyboard navigation; the dock window is never key (C9) and stays so. Keyboard access to
  a Mono is the existing per-Mono hotkeys (`GPUI/monos/hotkeys.rs`, which assign digits to Monos),
  unchanged.
- **Strings.** The app has no localization framework (no i18n or gettext dependency in
  `crates/monocode-gpui`; its UI strings are English literals). The dock keeps every user-visible
  string (the four status texts, the three menu items, Settings copy) in one module so a
  later localization is one change, and the status strings come from `DockState` only (section 13).
- **Zero Monos.** With the dock on and no seat, no window exists (an empty dock would be invisible
  but would still hold a window). The Settings page shows a line: "Agent Dock is on. It appears when
  you have a Mono or the Chief." The same line shows when `prefs.monos` is off, with a link to the
  Monos setting.
- **Relaunch.** `agent_dock` is a saved preference, so the dock is restored at start when it was on;
  the window is created after the main window, so "follow the main window" has a window to follow.
  Hiding the dock from its right-click menu or the tray item writes `agent_dock = false`, so it stays
  hidden after relaunch.
- **Several zptah windows.** "The main window" is the one `Monos.parent_window` points to
  (`GPUI/monos/mod.rs:201`, set at `:416`), the window the app was started with. The panels, the
  Quick Composer and the dock are not main windows. If that window is closed (the app can run from the
  tray, `close_to_tray`), the dock follows the primary display.
- **Dev and Prod together.** Native Dev uses its own data and app (`DEV_DATA_DIR`,
  `crates/monocode-core/src/brand.rs:13`), so a Dev build and an installed zptah can both run, each
  with its own dock on the right edge, overlapping. This is a developer-only case. Default for a
  Dev build: edge `left`, so the two never overlap; the user can change it. Documented in the
  Settings help text for Dev builds only.

## 7. Placement and displays

### 7.1 Choosing the display

`resolve_display(choice, displays, main_display) -> DisplayId`:
- `FollowMain`: the display of the main window (`Window::display`, `window.rs:3135`), else the
  primary display.
- `Main`: `primary_display()` (the macOS menu bar display).
- `Specific(key)`: the display matching `key`, a `DisplayKey { uuid: Option<String>, bounds: Rect }`
  (uuid first, then bounds, as 7.4; `uuid()` can fail, `V/gpui-pre/src/platform.rs:613`, so the
  key never relies on the uuid alone); if it is not connected, fall back
  to `FollowMain`'s result. The saved choice is not overwritten, so the dock returns when the
  display does.

"Follow the main window" re-resolves on: main window moved or resized (`on_moved`, `on_resize`),
enter or leave full screen, and `DisplayEvent` (3.6).

### 7.2 The dock rectangle

Pure function `dock_rect(work_area, edge, offset, seat_count, scale) -> Bounds`. The work area is
`PlatformDisplay::visible_bounds()`, which excludes the menu bar and Dock (3.6). Height is
`seats * slot + padding`, scaled by `size_percent / 100`, and at most the panel's height (560, not scaled) and the work area's height
(O2); beyond that the window keeps the maximum height and the column scrolls (6.1.1). The vertical
position is `offset * (work_height - dock_height)`, clamped, with `offset` in `0..=1` (default
`0.5`). The x position is the work area's edge. Seat and slot sizes are in section 9.

**Rail profile (follows openbot's numbers).** The window is `54 * seats + 72` px tall at 100 percent
and 64 wide: a 24 px flare zone above the band, the band (`54 * seats + 10`: 10 px padding, seats at a
54 px pitch), and a 38 px handle zone below it. The band's ends are a convex shoulder (radius 20) on
the inner side and then a concave quarter-circle fillet (radius 24) that flares into the screen edge,
meeting it 24 px beyond the band end, at both ends, mirrored on the left edge. The drag handle is a
quarter-circle arc (radius 24, stroke 4, round caps, the dock fill) under the bottom flare: its circle
is centred 34.5 px in from the screen edge and 35 px below the band end, and the arc runs from the
circle's top to its screen-side point. Hover (stroke 5.5) and drag (stroke 6) move it 2 and 3 px
toward the rail; its hit area is a band of 20 px around the arc (10 px each side). A drag starts from
the drawn shape (7.3) or the handle band; a press on the window's transparent corners (above the
shoulders, beside the flares) starts nothing. The window is a whole number of points wide (rounded up)
so the fill reaches the screen edge at any size. At the default offset 0.5 the band, not the window,
is centred (the window is 7 px lower than centred at 100 percent); offsets stay `0..=1`, the two
halves of the range are linear. Auto-hide tucks 900 ms after the pointer left and slides the whole rail
off screen. On macOS nothing stays at the edge once it rests (10.7); on Windows and Linux only the straight edge strip bar stays as the way back. The fill is `#0d0d0d` in a dark and `#e8e8eb` in a
light theme. Badges sit at the avatar's bottom-right with a ring in the dock fill. The open seat has
no extra indicator, only the 1.12 scale and the neck.

### 7.3 Drag

A drag on a seat's grip (or a long press on any seat; the exact gesture is part of the view design,
with the seat click still the primary action) moves the dock along the edge. Only `y` changes;
`edge` never changes by dragging. During the drag the dock follows the pointer; on release it
settles with a light spring (D7), and `DockAction::Moved` saves `offset`.

### 7.4 Per-display offsets and recognition

Stored in `Preferences` as a list of `{ key: DisplayKey, offset: f32 }` (`DisplayKey` of 7.1), at most
16. Lookup order for a display: (1) same `uuid`, (2) same `bounds` (x, y, width, height) among
entries whose uuid is not connected, (3) default `0.5`. This is openbot's idea (match a returning
display by bounds), strengthened by the uuid GPUI already provides (C1). Entries for displays not
connected are kept (so an unplugged display's offset survives) and the oldest beyond the cap are
dropped. "Reset position" clears the offset of the current display.

## 8. The panel from a seat

### 8.1 What changes in `floating.rs`

`open_floating(id, cx)` gets a sibling `open_floating_at(id, placement, cx)`; `open_floating` calls
it with today's top right placement, so the tray, hotkey and Chief paths keep today's behavior.
`Placement::Dock { display, anchor: Point, toward: Edge }` positions the panel inside the work area,
on the side of the dock facing the screen centre. Bounds come from the pure `placement::panel_rect`.
The `Floating` view and its window options (`window_min_size` 370 by 420, resizable,
`floating.rs:697`, `floating_panel(window, true)`) are unchanged, except for the dock panel's look.

**Panel look and placement (changed on 2026-12-05).** The owner asked for the dock to look and feel
like openbot's agent dock, so the dock panel is 380 by 560 (the 370 minimum width does not force
more), `PANEL_GAP` 18 from the rail's inner edge, and **centred vertically on the rail**, not on the
clicked seat (clamped into the work area). It is the dock's own fill (`look::dock_fill()`) with a
24 radius, with no frame ring, no lighter inner card, no outline and no system shadow; its window is
transparent so the corners show. Tray and hotkey panels are unchanged (their own frame and card).
Because every seat gets the same panel rect, switching seats never moves the panel (8.2).

### 8.2 "Grows out of the seat"

A panel cannot be sized from a 36 px seat: it has a minimum size of 370 by 420
(`floating.rs:697`) and is resizable. Also GPUI lays a window's content out against the window size, so
animating the real panel's size would relayout the whole conversation every frame, a cost the code
already warns about (`floating.rs:584-587`, one chat measured in two windows relayouts against each
other). So the real panel's size is **never animated**.

Decided (O9): the panel really grows out of the seat, and the **ghost frame is the phase 1 design**.

- **Phase 1: the shape.** A separate lightweight window (the "ghost", also called the shape
  window), with no chat inside, draws the **body** and the **neck** as one continuous fill in the
  dock's own colour (`look::dock_fill()`, made opaque), with no seam, hairline or outline (changed on
  2026-12-05, when the owner asked for openbot's look and feel), so the rail, the neck and the panel
  read as one shape. The numbers follow openbot's agent dock (behaviour and numbers only, no code).
  - **Two phases of one progress `p`** (`placement::drop_rect`, open spring 190/19). Until
    `p = 0.42` (`SLIDE_END`) a seat-sized droplet leaves the seat: its screen-side edge slides
    from the seat's to the panel's rail-facing edge with an ease-out (quadratic), while its height
    grows from the seat to the rail's room (the shape without its padding). After it the height
    grows to the full 560. The width is `seat + (panel - seat) * p^(1 + 0.7 * mode)`: linear while
    opening, `p^1.7` while closing (it narrows sooner), where `mode` blends the open path into the
    close path with the 170/19 spring. A closing droplet stops at a seat-sized zone (1.1 seats
    either side of the seat) instead of the rail's room. The corner radius goes from 22 to 24 as the
    height grows. At `p = 0` the body is the seat. There is no goo or blur (D7).
  - **The neck** (`neck.rs`) is an hourglass across the 18 pt gap at the open seat's height: 60 pt
    tall where it meets the panel and the rail, 20 pt at the waist (both at 100 percent; they scale
    with the dock size setting like the seats, the 18 pt gap does not), running 12 pt into both, in
    the same fill. Its centre is the neck spring's height (`NECK_SLIDE`, 210/13), clamped to the
    straight part of the rail (off its rounded corners) and of the panel's edge. It appears from
    `p = 0.336` and is full at 0.636 on open, and stays while `p > 0.16` (full from 0.36) on close
    (`neck::free`).
  - **The content** of the real panel arrives only in the last part of the open: it fades in
    between 86 and 100 percent of the progress (`CONTENT_FADE_START`, `CONTENT_FADE_END`,
    smoothstep, as openbot's last 14 percent) and slides `CONTENT_SLIDE_PX` (8 px) from the seat
    side into its place. The slide moves the chat inside the panel (an offset of the chat subtree in
    `Floating`), not the window, so the opaque window never hangs past the body under it; only
    under reduced motion, which has no body, is the window's origin moved (`setFrameOrigin`, no
    relayout). The 40 to 85 percent window of the first design is replaced: the ghost handoff is not broken, because by 86
    percent the body is within about 10 percent of the panel's size and has the same fill, and
    the content (no scale, since a window cannot scale its content) sits on it. The real panel is
    created (or moved, for a reused `dock_panel`) at its final size and place, transparent
    (`alphaValue` 0, not ordered out, so its layout is ready and the swap costs no relayout). At
    rest the shape window keeps only the neck. Close is the reverse with the close spring (280/33):
    the content fades out first (the last 14 percent), then the body narrows back into the seat,
    the neck goes while `p > 0.16`. Only the shape changes size; it has no conversation, so its
    size is not bound by the panel's minimum (370 by 420) and its frames cost only a rounded rect
    and a path.
  - The shape window is created once with the dock and reused (ordered out between uses, closed
    with the dock): `WindowKind::PopUp`, `Transparent`, never key (`can_become_key = false`, 10.1),
    **below the dock and the panel**: `GHOST_LEVEL` (23) < `DOCK_LEVEL` (24) < `PANEL_LEVEL` (25).
    Showing it with `orderFrontRegardless` therefore never raises it over the dock (which covers
    the neck's seat end) or the panel (whose content it must not clip). It ignores mouse events for
    its whole life, is excluded from the `pulse` predicates like the dock (11.1), and is hidden
    from capture when the dock's capture setting is on (10.4).
  - Its frame per tick is `setFrame` from the spring (`placement::drop_rect(seat, panel, edge,
    room, p, mode)`, pure) and the window is the bounding box of body, neck and seat. A frame less
    than 1 px from the last is skipped.
  - Switching seats while a panel is open (A then B) does **not** close it and does **not** move it
    (changed on 2026-12-05: the panel is centred on the rail, so it is the same rect for every
    seat). Only the neck moves: its height springs to B with 210/13 (a wobble). The chat is swapped
    in at the click and fades in from opacity 0 while rising 8 px over 340 ms with an ease-out
    (`SWITCH_FADE_SECS`; openbot also blurs it by 4 px, which GPUI cannot do). The ghost body stays
    under the panel and the panel window stays opaque (only when `switch_fades()`, that is the progress is
    past `CONTENT_FADE_START` and motion is not reduced: `start_hidden` false, alpha 1, not moved; otherwise
    `start_hidden` is true and the open goes on, with the droplet's seat anchor springing to the new seat
    with the same 210/13 so its top and bottom never jump): only
    the chat subtree inside it fades (opacity 0 to 1) and rises, so the fill never blinks. The open seat's scale goes
    from 1.12 back to 1 for A and from 1 to 1.12 for B (the seat's own spring; the controller only
    changes which seat is open at the click). A click during an animation retargets; it never
    queues. A click on B, the seat the panel now shows, while its chat fades in closes the panel from
    the opacity the chat has; a click on A switches back. If the seat clicked is already shown in a
    tray panel, that panel is focused and the dock panel closes at once, with no animation.
  - The shape window never takes key or focus; the real panel gets key with `activate_window` at
    the moment it is shown (the `floating.rs:671` call), so the first typed key reaches it (spike
    item 2).
  - The dock panel has no Mono rail of its own (the dock is the rail), so it is the 380 pt chat
    only (`placement::PANEL_WIDTH` 380, `PANEL_RADIUS` 24). Tray and hotkey panels keep their 56 pt
    rail (440 pt).
  - Panels that do not come from the dock (tray, hotkey) open as today, with no shape.
- **Reduced motion.** Under `reduce_motion` (fed by the OS, 10.2) there is no ghost, no growth and
  no spring: the panel fades in over about 120 ms (linear) with a translate of about 24 px from the
  seat side toward its place, and closes with the reverse. A seat switch swaps the chat and fades
  the panel in again the same way. There is no neck (no shape window) and no droplet. Only `setFrameOrigin` and `alphaValue`
  change, no relayout. The controller drives these two values itself, because `with_spring`'s
  reduced path jumps to the end value (3.6). This is the only phase 1 use of fade and translate.
- **Fallback.** Fade and translate (as above, with the 190/19 and 280/33 springs) replaces the shape
  only if the spike shows the ghost frame too costly (criteria in section 14). In that case
  work **stops and the owner is asked** before the fallback is adopted; it is not switched silently.
- The spike measures, on a real conversation with a long transcript: the chat relayout cost per frame
  if the panel's size were animated (to document why it is not), the cost per frame of the ghost
  frame, and of fade and translate (for the reduced-motion path and the fallback).

### 8.3 Rules

**One dock panel.** `Monos` keeps `dock_panel: Option<WindowHandle<Floating>>`, the one panel that
the dock owns. `open_floating_at(id, Placement::Dock { .. })` reuses **exactly that handle**: if it
exists, it `select`s the new Mono in it and moves it to the new seat; if it does not exist (never
opened, or closed), it creates a panel as today and stores the handle. The existing reuse loop
(`floating.rs:640-660`) is not used for the dock; and the tray path skips `dock_panel` when it looks
for a hidden panel to reuse, unless `dock_panel` already shows that Mono. So:

- Click seat A, then seat B: the same window switches from A to B and moves; there is never a second
  dock panel.
- Click the open seat again: `ClosePanel` (`hide_floating`, `floating.rs:607`), `dock_panel` stays
  stored and hidden for reuse.
- **A Mono already shown in another panel** (opened from the tray or the hotkey). A chat is drawn in
  one window only (`floating_shows`, `floating.rs:584-587`), which forces a choice. Rule: the dock
  **focuses that panel and does not move it** (`focus_chat`, then `orderFront`); if `dock_panel` is
  showing another Mono, it is hidden first (so the dock still has one panel at a time). The seat shows
  as "open" while any panel shows that Mono. This keeps "never reuses a tray-opened panel's position".
- Opening a Mono from the tray while the dock panel shows it: the dock panel is brought back in
  place, and not moved.
- Panels opened from the tray or hotkey are otherwise untouched and may coexist (their stepping
  logic, `floating.rs:677-697`, is unchanged).

**The Chief seat.** `open_chief_panel_at(placement)` is added next to `open_chief_panel`. It runs
what `open_chief_panel` runs, `self.peer.queue_shown.clear()` and `chief_sync_cards(cx)`
(`chief_ui.rs:412-417`), and opens with `open_floating_at(CHIEF_ID, placement, cx)` in between.
`open_chief_panel` calls it with the top right placement and keeps its behavior.

**Esc (O4, decided).** While the panel that `dock_panel` points to is shown, Esc **always closes
it** (`hide_floating`, `floating.rs:607`, the same close as a second click on the open seat), also
while the Mono is running. Closing **never stops or cancels the turn**: the turn keeps running, the
seat keeps its working animation, and reopening the seat shows the turn in progress. Rules:

1. **Handled inside wins.** An Escape consumed inside the panel does only that and does not also
   close: the completion menu (`Dismiss` in context `Completion`, `composer_completion.rs:58`), the
   code editor completion (`input.rs:145`), a popover (`Cancel`, `popover.rs:852`, which stops
   propagation of what it consumes, `:828`, `:1910`, `:1921`), the focused browser card
   (`browser_cards.rs:371`) and the conversation's transient surfaces (`dismiss_transient`:
   transcript selection, response menu, git or cloud picker, menu, `conversation.rs:3238-3258`).
   Whether the panel's root listener still sees an Escape that one of these consumed is not
   established by reading the code, so the implementation first adds a failing test for each and then
   gates the close on a "handled" signal: an action-bound Escape (`Dismiss`, `Cancel`) never reaches
   `on_key_down`, and for the key-down handlers (browser card) and `dismiss_transient` the root calls
   `dismiss_transient` first and closes only when it returned `false` and propagation was not
   stopped. One Escape does at most one thing.
2. **A pending "edit last turn" is handled inside.** `stop_if_busy` cancels it first today
   (`conversation.rs:3261-3263`). In a dock panel Esc calls only `cancel_edit_last_turn`; when that
   returns `true` the Escape is consumed and the panel stays. It never falls through to `stop`.
3. **No stop path fires.** For a dock panel the root `on_key_down` (`floating.rs:451-455`) calls the
   new `close_from_dock` instead of `this.stop(cx)`; it never calls `Floating::stop` or
   `stop_if_busy`. No other Esc-to-stop binding can fire in a panel window: `Session: Stop` is the
   shell's `DismissMenu` in the `Workspace` context (`shell.rs:277`, `:295`, handled at
   `:10167-10169`), and the panel window has no `Workspace` context (3.3). A test asserts it.
4. **Other panels unchanged.** A panel opened from the tray or the hotkey (not `dock_panel`) keeps
   today's Esc: it stops a running turn and does not close. If a Mono shown in a tray panel was
   focused from its seat (it is not `dock_panel`, see above), Esc there keeps the tray behavior.
5. **Stopping from a dock panel** stays possible through the composer's Stop button, which is
   unchanged.

**Window order.** The dock sits at level 24 and every panel and the Quick Composer at 25 (C7), so a
click on the dock can never order the dock above a panel, and the Quick Composer always stays above
the dock. The shape window is at 23, below both (8.2). Belt and braces: after every dock click the dock panel gets `orderFront`. Within level 25
nothing about the order of panels and the Quick Composer changes. The panel stays open when the user
clicks elsewhere (no auto-dismiss), as today.

## 9. Animation (phase 1)

All timing through GPUI springs and `with_spring` (3.6). Constants are starting values, from the
owner (D7) and from openbot's published behavior; they are tuned on a real dock.

| Motion | Value | Notes |
|---|---|---|
| Seat appear | spring 210/13 (stiffness/damping, mass 1), from scale 0 | "WOBBLY" |
| Seat disappear | scale to 0 | same spring family, no overshoot kept |
| Reorder | spring, seat y from old to new slot | when roster order changes |
| Hover | scale 1.06, 160 ms | no div scale: seat sizes computed per frame, or the seat drawn as an `Svg` |
| Press | scale 0.92, 160 ms | |
| Panel open | spring 190/19 | two phases (8.2, O9, changed 2026-12-05): a seat-sized droplet slides to the panel's rail-facing edge until p 0.42, then grows to 380 by 560; radius 22 to 24; one fill with the rail |
| Panel close | spring 280/33 | the reverse, the width narrows as `p^1.7`, to a seat-sized droplet; `mode` blends with a 170/19 spring |
| Neck | hourglass 60 / 20 / 60 pt at 100 percent (scales with the dock size), 12 pt into each shape | appears from p 0.336 (full at 0.636) on open, stays while p > 0.16 on close |
| Panel content | fades in between 86 and 100 percent progress and slides 8 px from the seat side | the last part only (openbot's 14 percent); the reverse on close |
| Seat switch (panel open) | neck height spring 210/13; chat fades in 340 ms ease-out from opacity 0, 8 px down | the panel does not move; no blur (GPUI) |
| Seat column scroll | wheel and trackpad deltas, clamped; keep-in-view uses the reorder spring | 6.1.1 |
| Drag release | light spring (about 300/30, from openbot's follow spring, tune) | |
| Working avatar | existing: `Rate::Half`, swap about 333 ms, hop `0.9` | reuse `avatar()` |
| Waiting ring | slow amber pulse, one period about 2.4 s | canvas ring, not a lease at `Smooth` |
| Idle blink | about 150 ms every 5.2 s | one-shot timer (C6) |

Seat geometry: a 44 px slot with a 40 px avatar at 100 percent (the dock draws the pixel art itself
40 px wide, so it fills the avatar box; the shared `avatar()` leaves a quarter of its box empty and the
sidebar keeps it), scaled by the size setting. Pixel art is crisp at any integer multiple; the dock
chooses sizes so the 16-unit grid lands on whole pixels where it can.

Dropped (D7): blur, goo, mask fade. Phase 2: neck (canvas path between panel and seat), stretch with
drag velocity (reference constants `STRETCH_FOLLOW` 300/30, `TUCK` 260/22, `MAX_STRETCH` 14,
`STRETCH_PER_SPEED` 9, `TUCK_DISTANCE` 96, ideas only), tuck for auto-hide, a straight edge strip bar.

Under `reduce_motion` (section 10.2): no hop, no pulsing ring, no springs (state changes jump to
their end value), no blink, no ghost frame (the panel uses the short fade and translate of 8.2);
badges draw statically. This follows `pulse::request` returning `false`
(3.5) and `with_spring`'s reduced path (3.6).

## 10. Platform window layer (macOS)

### 10.1 The window

One `WindowKind::PopUp` window, `titlebar: None`, `is_resizable: false`, `is_minimizable: false`,
`window_background: Transparent` (not `window_backdrop`, 3.1), `display_id` of the resolved display,
app id `app.zptah.desktop.agent-dock`. After opening, `configure` applies what
`traffic_lights::floating_panel` does (level 25, `CanJoinAllSpaces | FullScreenAuxiliary |
IgnoresCycle`, hidden window buttons, `traffic_lights.rs:117-143`) plus: no shadow, the level set to 24 instead of 25 (C7), the pointer policy of 10.3, and
**never key** (C9). The dock has no text control, so it never needs key. Every GPUI window on macOS
answers `canBecomeKeyWindow` with `YES` (`V/gpui-pre-macos/src/window.rs:438-441`), so this needs a
mechanism:

1. **Default: a vendor flag.** `WindowOptions` gets `can_become_key: bool` (default `true`, so no
   other window changes); the macOS window state keeps it and `canBecomeKeyWindow` reads it instead
   of the constant `yes` (the method is registered per window class, so the answer is looked up from
   the window's own state). Files in section 16.
2. **Fallback, app-side, no vendor change:** after each click on a seat, hand key back at once:
   `activate_window` on the dock panel (the call `floating.rs:671` already uses), and `orderFront`.
   This leaves a short moment where the dock is key and the panel is not, so typing during that moment
   is lost, which is why it is the fallback and not the default. Spike item 2 decides.

A window that cannot become key must still receive mouse events when another app is frontmost
(`acceptsFirstMouse`, hover, click, drag). That is part of spike items 1 and 2.

It is closed, not hidden, when the dock is off (D10: no window when off).

### 10.2 Reduced motion from the OS (C2)

On macOS read `NSWorkspace.accessibilityDisplayShouldReduceMotion` at start and observe
`NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification`, then call `App::set_reduce_motion`.
This is done once, app-wide, from `platform::reduce_motion` and an observer started with the
controller; if the vendor change in section 16 is made, GPUI does it itself. Effect: every
animation in the app respects the OS setting, not only the dock. This is a visible behavior change
for users with Reduce motion on, so it ships in its own commit and is called out in the PR.

### 10.3 Click-through (spike item 1)

The dock window is larger than its seats, and clicks on the empty part must reach the app below.
There is no per-region hit testing on macOS in GPUI (3.6). Two candidates, both tried in the spike
and one chosen:

- **A. `ignoresMouseEvents` toggling** from the pointer position (openbot's approach): the window
  ignores events by default, and a mouse-move source flips it to accept while the pointer is over a
  seat rect. Needs a pointer source while the window ignores events (a global mouse-moved monitor or
  a polling timer only while the pointer is near the dock), which is a cost to measure.
- **B. Hit-test blocking in the view**: the window always accepts events, and the view returns
  "not handled" for empty areas so the click falls through. On macOS an `NSWindow` that accepts
  events consumes the click at the window-server level, so this may not pass clicks through at all.
  It is tried because it is the simplest if it works.
- **C. Keep the window exactly as large as the seats** so there is no empty area. This is the
  fallback when the panel does not need the dock window to be wider (section 8 uses a separate
  panel window, so the dock window can stay narrow). The spike measures whether C alone suffices; if
  it does, A and B are not needed. The window is then `seat_width x column_height`, and the hover
  card and the right-click menu are shown as in 10.6.

Pass: click on an empty area reaches the app below on the first click with no visible delay; hover,
click and drag on seats keep 60 fps or better on a 120 Hz display, measured as in 11.2 (release
build, Instruments Animation Hitches or the frame log, 30 seconds); stable with a transparent Metal
layer for 30 minutes.

### 10.4 Capture exclusion (spike item 5)

`NSWindow.sharingType = .none` on the dock window only. Must hold for the system screenshot tool,
`screencapture`, and a screen-share to a video app. If the spike shows it does not hide the window
from at least the system screenshot and Zoom/Meet style sharing on a current macOS, the setting is
dropped (D8).

### 10.5 Full-screen detection (spike item 4)

Goal: hide the dock while another app has a full-screen window on the dock's display, show it again
after. Candidates, tried in the spike: `NSApplication.presentationOptions` of the active app (only
visible for the own app, likely insufficient); `CGWindowListCopyWindowInfo` for a layer-0 window
covering a whole display (needs no permission for geometry and owner, but window names need Screen
Recording permission, which is not requested); and the active Space type. If none works without a
new permission prompt, the setting is dropped (D8). The dock is a `FullScreenAuxiliary` window, so
by default it **can** show over another app's full-screen Space; this is the reason for the setting.

### 10.6 Right-click menu and hover card on a never-key dock

The dock is never key (C9) and never activates the app, so neither surface can rely on focus,
key events or the app's in-window popover dismissal.

**Right-click menu (D3: "Open in main window", "Hide dock", "Dock settings").**
- **Default: a native `NSMenu`**, built in `platform/macos.rs` the way the tray builds its menu
  (`NSMenu`, `NSMenuItem`, one closure with an id string, `GPUI/monos/status.rs:7`, `:91-125`), and
  shown with `popUpMenuPositioningItem:atLocation:inView:` at the click point in the dock's content
  view. AppKit runs the menu's own tracking loop: it needs neither the dock nor the app to be key or
  active, closes on an outside click, on Esc and on item choice by itself, and draws above every
  window. Item choice maps to `DockAction::{OpenMainWindow, HideDock, OpenDockSettings}`. The
  trait gets `fn show_context_menu(&self, window: &Window, at: Point<Pixels>, items: &[MenuItem],
  on_pick: Box<dyn FnOnce(&str)>)`.
- **Fallback (only if spike item 1 or 2 shows the native menu misbehaves on the non-activating
  panel, for example it activates zptah or takes key from the open panel):** the menu is drawn with
  the app's popover content in a **helper window**: `WindowKind::PopUp`, `Transparent`,
  `can_become_key = false`, level 24 (the dock's level), never activating, excluded from the
  `pulse` predicates (11.1) and hidden from capture when the dock's capture setting is on (10.4).
  Because it never becomes key it cannot use the popover's own outside-click and Escape handling, so
  it closes through a **global mouse-down monitor** (`NSEvent
  addGlobalMonitorForEventsMatchingMask` for left and right mouse down, which needs no permission
  for mouse events, plus a local monitor for clicks in zptah's own windows outside the helper), on
  item choice, when the dock hides or moves display, and when the pointer leaves for longer than
  3 s. Escape cannot reach it (a global key monitor would need the Accessibility permission, which
  is not requested), which is why the native menu is the default. The monitors exist only while the
  menu is shown.

**Hover card (name and generic status, D9).**
- A **helper window** like the fallback above: `PopUp`, `Transparent`, `can_become_key = false`,
  level 24, `ignoresMouseEvents = YES` for its whole life (it never takes a click or hover, so it
  cannot steal the pointer from the seat), excluded from the `pulse` predicates and from capture
  with the dock. Created once with the dock and reused, closed with it.
- Placed beside the hovered seat toward the screen centre (`placement::hover_card_rect`, pure,
  clamped to the work area). Shown after a 300 ms hover delay; hidden on mouse exit, on click, on a
  drag start, on scroll (6.1.1), and while a panel animates. Hover comes from the dock window's
  mouse tracking (`add_mouse_tracking_area`, `V/gpui-pre-macos/src/window.rs:1528`), which must
  deliver moves to a non-key window while another app is frontmost: spike item 1 checks it.
- It is drawn in the hover card window, not in the dock window, so the dock window can stay exactly
  as wide as the seats (10.3 C), and its click-through regions never include the card.

### 10.7 Hidden edge: a tucked dock leaves nothing on screen (macOS)

The tuck slides the dock straight off the screen edge in one continuous motion: no strip bar is
drawn on macOS (`TuckPose.strip` is false there) unless the edge watch cannot be installed (below). The window is ordered out
(`set_visible(false)`) as soon as the slide ends, that is on the first spring step where the
progress reaches 1, without waiting for the underdamped tuck spring to settle (`AutoHide::slid_out`,
a latch cleared by any move back toward shown). `AgentDock::dock_visible` is the one place that
decides whether the window is in: it is false while another app is full screen (10.5) or while the
dock rests hidden, and every path that orders the window (full screen, the hidden edge, a window that
reopens tucked) goes through `set_dock_hidden` with that answer. There is no setting for a strip on
macOS (the former `agent_dock_edge_strip` value is ignored when read). Windows and Linux always keep
the visible strip until phase 3 (`DockWindowPlatform::hides_when_tucked` is false there). If the edge
watch cannot be installed on macOS, the strip is drawn as the fallback so the dock stays reachable.

**Reveal by pointer.** A window that is ordered out gets no hover, so the way back is a pair of
`NSEvent` mouse monitors: `addGlobalMonitorForEventsMatchingMask:handler:` (pointer over another
app) and `addLocalMonitorForEventsMatchingMask:handler:` (pointer while this app is active; it returns
the event unchanged), both for `MouseMoved | LeftMouseDragged | RightMouseDragged | OtherMouseDragged`,
removed with `NSEvent removeMonitor:`. Global monitors of mouse events need no Accessibility
permission (Apple documents the restriction for key events only), so the reveal works with no prompt.
The monitors exist only while the dock rests tucked with auto-hide on and a place on a display: they are
installed when it comes to rest, and removed when it is revealed, auto-hide is turned off, the dock is
closed or hidden for a full-screen app, or the controller is dropped. They are rebuilt when the
display layout changes: GPUI's display observer does not report a rearrangement or a primary change
(its bounds origin is always 0), so an `NSApplicationDidChangeScreenParametersNotification` observer
lives with the monitors and re-runs the sync, and the zone's global rect is part of what the watch
was built for. If the monitors or that observer cannot be installed the window stays as the strip
(drawn as the fallback), never an unreachable dock.

**Edge zone.** The rect the strip used to occupy, `tucked_frame(dock, edge, 1.)`: `STRIP_WIDTH` wide at
the dock's screen edge, along the dock's vertical span. It is converted once, when the monitors are
installed or the geometry changes, from the dock's display-relative top-left space into AppKit's
global bottom-left space (the display's `CGDisplayBounds` origin, and the primary display's height for
the y flip). The zone ends exactly at the display's edge and is never padded past it: the test is
exclusive at the zone's far x end, so the first column of a display flush on the other side does not
count, and inclusive elsewhere.

**CPU.** The callbacks run on every mouse move, so they do the least possible: read
`NSEvent.mouseLocation` and compare it with the cached zone (`EdgeWatch::moved`). Only a transition
(entering or leaving the zone) is sent, through an unbounded channel whose receiver task sleeps on the
GPUI executor; a move that stays outside or stays inside touches no GPUI state, wakes no executor and
requests no frame.

**Dwell.** Entering the zone starts a 200 ms dwell (`REVEAL_DWELL`); leaving cancels it; when it
elapses with the pointer still inside, the dock is revealed. Sweeping across the edge does not open
it. A pointer already resting in the zone when the monitors are installed counts as an entry
(`pointer_in`), so resting at the edge brings the dock back. A reveal brings the dock back like a hover
that has not arrived yet: the leave delay (900 ms) starts at once and the window's own hover cancels
it. A pointer that rests on the shown dock without moving gets no hover from the window, so when that
delay is up after a reveal with no hover since, the system is asked where the pointer is
(`pointer_in` on the dock rect): over the dock, the delay starts again; away, the dock tucks. A
pointer that never reaches the dock therefore does not leave it open.

## 11. Performance

### 11.1 Rules

- Off: no window, no timers, no observers beyond the preference. `Show Agent Dock = off` frees all.
- On, nothing animating (no working or waiting Mono, no hover, no running spring, no drag): **no
  frames are requested**; the window is redrawn only when the presentation changes. Near 0 CPU.
- Working avatars lease `pulse` at `Rate::Half` (about 15 fps) like the rail does.
- **The dock must not change how the rest of the app is slowed (C8).** Today the clock slows every
  loop by whether any window is visible (`app_visible`) and whether any is active (`app_active`,
  `window_inactive`), `GPUI/pulse.rs:220-229`, `:273-297`. A dock window that is always visible
  would make `app_visible` always true, so while the main window is hidden (close to tray) the rail's
  and the spinners' loops would run at 2 times slower instead of 8 times: a CPU regression for the
  whole app. Design:
  - `pulse` gets `pub(crate) fn exclude_window(id: WindowId)`, called when the dock window is
    created, and a matching include on close. `app_visible`, `app_active` and `window_inactive` skip
    excluded windows, so with the dock open and the main window hidden the clock behaves exactly as
    it does without a dock.
  - The dock's own leases get their own stride: 1 while the dock window is visible (not occluded,
    screen on, `window.is_visible()`), `BACKGROUND_STRIDE` while it is not, and `INACTIVE_STRIDE`
    is not applied to it (the dock is never active by design). The clock sleeps for the smallest
    stride any lease needs, so a dock lease does not speed up other leases: each lease is only
    notified on its own stride.
  - **How a lease is known to be the dock's.** Leases are keyed by view (`EntityId`,
    `Clock.leases`, `GPUI/pulse.rs:75-77`), not by window, so `pulse` keeps the window with the
    lease: `request_inner` (`pulse.rs:115-167`) already has the `&Window`; it stores
    `window: WindowId` in `Lease` (`pulse.rs:60-72`) when the lease is created, and a lease is a
    dock lease when that id is in the clock's `excluded: HashSet<WindowId>` (filled by
    `exclude_window`, emptied by the matching include). This is a view-to-window map held in the
    lease itself; a `dock: bool` flag set at request time would go stale if a view were ever drawn in
    another window, so the id is kept and checked at tick time. The dock, the ghost frame (8.2) and
    the hover card or menu helper (10.6) are all excluded windows.
  - **What `tick` returns.** Today `tick` (`pulse.rs:220-259`) computes one global `slowdown`, adds
    it to every lease's `pending` and returns `Some(slowdown)` as the ticks to sleep. With per-lease
    slowdowns it computes, for each lease, its own slowdown (the excluded-window rule above for dock
    leases, today's rule for the others, which now skips excluded windows), and returns the
    **smallest remaining stride** over all leases: `min(lease.rate.stride() * lease_slowdown -
    lease.pending)`, at least 1. Each lease's `pending` grows by the number of ticks actually slept,
    so a fast dock lease wakes the clock more often without notifying a slowed lease early, and a
    slowed lease still fires on its own stride. With no dock window every lease has today's slowdown
    and the return value equals today's (regression test below).
  - A test (Linux, in `pulse.rs`, which already has `real_focus` hooks for it): with the main window
    hidden and an excluded visible window, a non-dock lease still gets `BACKGROUND_STRIDE`, and a
    dock lease gets its own. A second test: with no dock window, the strides and `tick`'s return
    value are unchanged (regression guard). A third test: a dock lease at `Rate::Smooth` and a
    background lease at `Rate::Low` together make `tick` return 1 (the smallest stride) while the
    background lease is still notified only every `4 * BACKGROUND_STRIDE` ticks. The spike adds a CPU measurement (14): main window hidden, 3 spinners or
    working Monos in the rail, dock on and off, the same CPU within noise.
- The waiting ring is a canvas pulse at `Rate::Low` or a slower schedule (period about 2.4 s); it
  never takes a `Smooth` lease.
- No per-frame polling: displays by `observe_displays`, the main window by `on_moved`/`on_resize`,
  the roster by `cx.observe` on `Monos`. The 10.3 mouse source, if A is chosen, runs only while the
  pointer is within a margin of the dock.

### 11.2 Idle blink (C6)

A single timer per dock fires every 5.2 s (offset per seat as `avatar.rs:134`), requests about 150 ms
of frames, then stops. It is skipped while the dock is occluded, the screen is off, no seat is idle
or `reduce_motion` is on. Its cost is measured in the spike. Method: a release build (the native release profile, not
`native-dev`), an idle Apple silicon Mac on mains power, 12 idle seats, the dock on a
display and the main window hidden; `top -pid <pid> -stats cpu -l 60 -s 10` (or Activity Monitor's CPU
column read over the same 10 minutes) for the average, and `sudo powermetrics --samplers cpu_power -i
10000 -n 60` for the wakeups and power. Acceptance: average under 0.1 percent CPU over 10 minutes and
no more than 1 timer wakeup per second per seat group. The 60 fps check of 10.3 uses the same release
build, on a 120 Hz display, with Xcode Instruments (Animation Hitches) or the app's frame log
(`GPUI/frame_log.rs`) over a 30 second hover and drag session: no hitch longer than 2 frames.

## 12. Settings

New page Settings > Agent Dock with the Beta badge (`widgets.rs:44`, `beta_badge.rs:12`), hidden
when `platform().supported()` is false. Fields added to `Preferences` (`preferences.rs:21`), with
serde defaults, so an update leaves existing users at the defaults:

| Field | Type | Default | Notes |
|---|---|---|---|
| `agent_dock` | bool | `false` | "Show Agent Dock"; also set by the tray item |
| `agent_dock_display` | enum `follow` / `main` / `specific(DisplayKey)` | `follow` | list = connected displays; `DisplayKey` = uuid (optional) and bounds (7.1) |
| `agent_dock_edge` | `left` / `right` | `right` | |
| `agent_dock_size` | u32 70..=140 | `100` | slider, step 1 |
| `agent_dock_hide_fullscreen` | bool | `true` | only if spike item 4 passes |
| `agent_dock_hide_capture` | bool | `false` | only if spike item 5 passes |
| `agent_dock_offsets` | list (7.4) | empty | not shown; "Reset position" clears the current one |

Plus an explanatory line "Seats follow the Mono list in the sidebar" with a link that opens Monos.
There is no seat cap and no seat setting (O2 replaces D8's 12-seat constant). Out-of-range values are clamped on read. The tray menu item
"Show Agent Dock" / "Hide Agent Dock" (`status.rs:119-125` area, new id `agent-dock`, handled in
`monos/mod.rs:537` next to `composer`) toggles `agent_dock` and is only added on macOS.

## 13. Privacy

- The model that feeds the view (`SeatInput`) carries the Mono's name, mascot, color, and the flags
  of 6.2 and a count. It has no field for a session title, a question, an approval's text, a
  command or an error. The hover card is `name + one of four generic strings` (D9).
- Right-click menu items show no content.
- No new notifications or sounds (D4). The dock never reads or writes chat content.
- The capture exclusion (10.4) is for the dock window only and does not touch `floating.rs`; a panel
  opened from the dock is still capturable, as today (D9). The setting's help text says so.
- Stored data: only preferences of section 12; display uuids and bounds are local to the machine and
  not synced. They must not enter a log line at a level above debug.

## 14. Spike plan (phase 0, must pass before phase 1)

A throwaway macOS-only branch with a transparent `PopUp` window shaped like the dock, built on the
existing `floating_panel` configuration. Run on a real Mac with a Retina display, and with a second
display where item 3 asks for it. Each item gets a written verdict in the PR for phase 1 (`pass`,
`fail`, or `partial` with the fallback).

| # | Question | Acceptance criteria | On fail |
|---|---|---|---|
| 1 | Click-through | Clicks on empty dock areas reach the app below instantly and without jank; hover, click and drag on seats keep working; stable for 30 minutes with the transparent Metal layer; compare A, B, C of 10.3 and pick one. **Also (10.6, 6.1.1):** with another app frontmost, hover over a seat shows the hover card after the delay (mouse moves reach the never-key dock) and the card never takes the pointer; a right click shows the native `NSMenu` at the pointer, an outside click and Esc close it, and an item works; wheel and trackpad scroll reach the dock and scroll the column | **Stop and ask the owner** |
| 2 | Typing in a panel without activating zptah, dock and panel both open, and a dock that is never key | With another app frontmost, click a seat, type in the opened panel, and the other app stays frontmost and zptah is not activated; no keystroke goes to the other app. **The dock never becomes key (C9):** after clicking a seat, `NSApp.keyWindow` is the panel and not the dock, at every moment, also on a second click on another seat and while the panel animates; the first key typed right after the click reaches the panel (none lost); with the vendor `can_become_key = false` flag and, separately, with the app-side fallback of 10.1, so the verdict says which one is needed; mouse events still reach a non-key dock when another app is frontmost; the panel's ghost-frame open animation (8.2) does not break key status, and the ghost window never becomes key. **Also (10.6):** opening and using the right-click menu does not activate zptah, does not make the dock key and does not take key from the open panel (after the menu closes, the next typed key reaches the panel); the hover card window never becomes key. If the native menu fails this, the helper-window menu of 10.6 is tried against the same criteria | **Stop and ask the owner** |
| 6 | Ghost frame (8.2, O9) | On a 120 Hz display, release build, with a long real transcript in the panel: the ghost grows from the seat to the panel and back with no hitch longer than 2 frames (Instruments Animation Hitches or the frame log, 20 open and close cycles, switching seats included); main-thread time per ghost frame under 2 ms; no relayout of the conversation during the animation (frame log shows no transcript layout pass); no visible flash when the real panel replaces the ghost; the ghost is absent from capture when the setting is on | **Stop and ask the owner** before falling back to fade and translate (O9) |
| 3 | Display tracking | The dock follows the main window across displays, resize and full screen; unplug the chosen display: dock moves to the main window's display; plug it back (new id): dock returns to the saved offset by uuid or bounds; Spaces and sleep/wake keep it | Fix in the design; re-run |
| 4 | Full-screen detection | Detect another app's full screen on the dock's display and the return, with no new permission prompt | Drop the setting and its default (D8); feature continues |
| 5 | Capture exclusion | The dock is absent from a system screenshot and a screen-share, and present on screen; toggling works live | Drop the setting (D8); feature continues |

Also measured and written down: the cost per frame of the panel open animations of 8.2 (chat
relayout if the real panel were resized, the ghost frame, and fade and translate for the
reduced-motion path), the idle CPU of 12 idle seats with blink (11.2), the working-animation CPU
with 12 working seats, scrolling a 30-seat column (no hitch longer than 2 frames), and **the clock regression
check of C8**: main window hidden, the same rail loops, CPU with the dock on and off, same method as
11.2.
The spike code is deleted or rewritten for phase 1; it is not merged as is.

## 15. Test plan

### 15.1 Unit tests (Linux CI, no timing, no real windows)

All in `agent_dock/` modules, run by the existing GPUI test jobs.

- **Display choice** (`displays.rs`): follow main (main on display 2), main display, specific
  connected, specific disconnected falls back to follow-main and keeps the saved choice, no main
  window falls back to primary.
- **Placement math** (`placement.rs`): left and right edges, offset 0, 0.5 and 1, clamping,
  work area with a top inset (menu bar) and a bottom inset (Dock), 70 and 140 percent, a work area
  shorter than the dock, panel rect toward the screen centre on both edges and near corners.
- **Per-display offsets** (`displays.rs`): lookup by uuid, by bounds when the uuid is new, the
  default when unknown, cap of 16, reset, an entry whose bounds match two displays picks neither.
- **Status mapping** (`status.rs`): every combination of the flags of 6.2 against the priority table
  (waiting > failed > limit > unread), working plus unread, the Chief's count, count cap `99+`.
  Table-driven, one assertion per row.
- **Failed signal** (`GPUI/monos`, GPUI tests on Linux, using `finish_for_test`,
  `conversation.rs:3231`, for the turn's final status): a turn ending with an error status makes
  the seat `failed`; `"Ready"` does not; a status starting with `"Stopped"` does not; a usage limit
  gives `limit`, not `failed`; an outbox message with `error` gives `failed`; an id in
  `failed_reports` gives `failed`; a non-dismissed failed launch gives `failed` and a dismissed one
  does not; opening the panel clears it; opening the Mono in the main window clears it; the next
  `"Ready"` turn clears (a); a newer failure after the acknowledgment shows it again; waiting
  outranks failed and failed outranks limit and unread; a failed Mono that starts a new turn shows
  `working`; the hover text is "Error"; no error text
  reaches `SeatInput` (compile-time, as the hover-text test).
- **Hover text**: for every state the string is one of the four generic strings; a property test
  that no `SeatInput` field can reach it (compile-time: the function takes `DockState`, not the input).
- **Seat list** (`model.rs`): sidebar order preserved, Chief first, every Mono present (13 and 40
  Monos give 14 and 41 seats with the Chief; no cap, no `+N`), 0 shows nothing, `prefs.monos` off
  shows nothing, a reorder produces the new order.
- **Scroll math** (`scroll.rs`, 6.1.1): content shorter than the viewport gives offset 0 and no
  fades; content taller clamps at both ends; a wheel line moves one slot; top fade only when scrolled
  down, bottom fade only when content is hidden below; `keep_in_view` for a slot above, below,
  partly visible and already visible (no change); keep-in-view after a reorder moves the open seat
  and after a work area shrink; `hidden_tint` returns waiting over failed over none for hidden seats
  per side and ignores visible seats; a seat turning waiting while hidden does not change the
  offset.
- **Dock rect with overflow** (`placement.rs`): height capped at the panel height (560) at 70, 100 and 140
  percent, and at the work area; offset ignored (no travel room) when the dock fills the work area.
- **Settings persistence** (`settings.rs`): defaults on an old preferences blob (off, right, 100,
  true, false), clamping of size, round-trip of offsets.
- **Actions**: `DockAction` handling with a fake controller (open, switch, close-on-reclick, each
  context menu item).
- **Context menu and hover card** (fake platform, 10.6): a right click calls `show_context_menu`
  with exactly the three items; each id maps to its `DockAction`; the hover card is requested after
  the delay and hidden on exit, click, drag start and scroll; `hover_card_rect` stays in the work
  area on both edges.
- **Panel ownership** (`GPUI/monos`, GPUI tests on Linux, with `set_reduce_motion(true)`):
  - flow 1: seat A then seat B opens exactly one dock panel (same `WindowHandle`, one `Floating`
    shown by the dock), and `dock_panel` is stored;
  - flow 2: a Mono open in a tray panel P, then its seat: P is focused and not moved, the dock panel
    (if it showed another Mono) is hidden, no second window shows that Mono (`floating_shows` holds);
  - flow 3: the tray opens a Mono that the dock panel shows: the dock panel is brought back in place;
  - flow 4: the tray path never takes `dock_panel` as a hidden panel to reuse for another Mono;
  - `open_chief_panel_at` clears `queue_shown` and syncs the cards (the same assertions as the
    existing `open_chief_panel` tests), and `open_chief_panel` is unchanged;
  - Esc (O4): with an open popover, the completion menu, a focused browser card or a transcript
    selection, the Escape closes only that and the dock panel stays; with a pending "edit last turn"
    Esc cancels the edit and the panel stays; with nothing inside to dismiss and no running turn the
    dock panel closes; **with a running turn the dock panel closes and the turn keeps running**
    (`escape_probe`, `conversation.rs:3217`, shows `busy` still true, no `stopping`, no
    `notification_cancelled`, and `stop_if_busy` is never called); reopening the seat shows the
    same running turn; in a tray-opened panel Esc still stops a running turn and does not close;
    `DismissMenu` (`Session: Stop`) does not dispatch in a panel window (the panel has no
    `Workspace` context).
  - Ghost frame (8.2, with `set_reduce_motion(false)` and a fake platform): open creates no second
    `Floating`, the real panel is created at its final rect hidden and shown at 86 percent progress;
    a second seat click during the open retargets (one ghost, one dock panel); close hides the panel
    and leaves `dock_panel` stored; with `set_reduce_motion(true)` no ghost is shown and the panel
    appears with the fade and translate path. `placement::drop_rect` is unit-tested for p = 0
    (seat rect), p = 1 (panel rect), the slide end at the panel's rail-side edge, both edges and
    monotonic growth; `placement::panel_rect` for the rail-centred panel that every seat shares.
- **Pulse isolation** (`pulse.rs`): the three tests of 11.1.
- **Display key** (`displays.rs`): a `DisplayKey` with no uuid matches by bounds; a saved
  `specific` choice survives a display that comes back with a new id.

- **Hidden edge** (`edge_watch.rs`, `autohide.rs`, `monos/dock_tests.rs`, all Linux, injected clocks and a
  fake platform, no sleeps): the zone conversion (right and left edge, a secondary display) and its
  inclusive boundary at the screen edge; moves outside the zone give no transition, no notify and no
  redraw; the dwell (199 ms no, 200 ms yes, leaving cancels, re-entry starts over); a reveal tucks
  again after the leave delay when no hover arrives, and a hover keeps it; the tucked window is ordered
  out and the monitors installed once, removed on reveal and on close.

### 15.2 GPUI view tests (Linux)

Using `gpui::test`. The dock's view tests call `cx.set_reduce_motion(true)` themselves, as most
view tests in the crate do (a few tests set it to `false` on purpose to test animation, for example
`GPUI/pulse.rs:528`): seats render for a presentation, badge selectors exist, the right-click menu has the three
items, hover shows the generic text only. Selectors use `debug_selector` like `beta_badge`.

### 15.3 macOS-only tests

Marked `#[cfg_attr(not(target_os = "macos"), ignore = "<reason>")]` (CLAUDE.md, "Keep tests
Linux-portable"). Reasons, each specific: "needs AppKit NSWindow", "needs NSScreen". Cases:
`configure` sets level 24 and the Spaces behavior; `canBecomeKeyWindow` is `NO` for the dock, the
ghost frame and the hover card, and `YES` for a panel; the hover card ignores mouse events; the
helper windows are excluded from `pulse`; `pulse` ignores the dock window for `app_visible`; `sharingType` is `none` when requested;
`reduce_motion` read is a bool; the window is non-activating. These run on the nightly or dispatched
`native-macos.yml`, not on an agent's machine.

### 15.4 Manual checklist (macOS, before each release that changes the dock)

1. Fresh install after update: dock is off; turning it on shows seats on the right of the main
   window's display.
2. Click an empty dock area: the app below receives it. Click a seat: its panel opens beside it.
3. Another app frontmost: open a panel, type, confirm zptah is not activated and the other app
   keeps focus. Click a second seat and type at once: the first keys land in the panel.
4. Drag the dock to the top and bottom; quit and relaunch: same offset.
5. Move the main window to a second display: the dock follows. Unplug it: dock moves; replug: back.
6. Change Space and enter another app's full screen: the dock is hidden when the setting is on, and
   returns after.
7. Turn Reduce motion on in System Settings, with zptah running: hop, ring and springs stop.
8. Working, waiting, failed, limit and unread states each show their avatar and badge; waiting
   outranks the others.
9. Screen-share to a call app with the capture setting on: the dock is not in the shared image.
10. Enough Monos to overflow the work area (also at 140 percent size): the column scrolls with the
    wheel and the trackpad, fades show on the hidden sides, the open seat stays in view after a
    reorder, a hidden waiting or failed seat tints its fade. Reorder in the sidebar: seats slide.
11. Idle for 10 minutes with 12 idle seats: Activity Monitor shows near 0 percent CPU.
12. Quick Composer from the tray and the hotkey: unchanged, and always above the dock.
13. Open a Mono from the tray, then click its seat: that panel is focused, not moved. Click another
    seat: only one dock panel exists.
14. The dock with 0 Monos has no window and Settings says why.
15. Relaunch with the dock on: it comes back; hide it from the right-click menu and relaunch: it stays
    hidden.
16. Hide the main window (close to tray) with a few Monos working: Activity Monitor CPU is the same
    as with the dock off.
17. Make a Mono's turn fail (for example a harness that exits with an error): its seat shows the
    red dot and hover says "Error"; open its panel: the dot clears. Stop a turn: no dot.
18. Open a panel from a seat while its Mono runs and press Esc: the panel closes, the turn keeps
    running (working animation on the seat); reopen: the turn is still running. Esc with the
    completion menu open closes only the menu.
19. Click a seat: the ghost grows from the seat into the panel, and back on close; with Reduce
    motion on, only a short fade and slide. Right click: the native menu, Esc and an outside click
    close it, and typing in the open panel still works afterwards.
20. Auto-hide on: when the dock rests tucked nothing shows at the edge. Rest the pointer at the
    dock's edge for 200 ms: it slides back in; sweep across the edge quickly: it stays hidden. The
    tuck never shows a strip, not even for a moment before the window goes. No Accessibility
    prompt appears at any point.

## 16. GPUI vendor patches

Prefer an app-side implementation first (the app already reaches the `NSWindow`, 3.2). A vendor
patch is proposed only where it removes duplication, is the right layer, or the spike shows the app
cannot do it. Every patch is small, macOS-guarded, and follows the existing `no-op default` pattern
(`V/gpui-pre/src/platform.rs:1336`).

| Need | App-side first | Vendor files if needed |
|---|---|---|
| macOS click-through | `ignoresMouseEvents` toggle and a mouse source in `agent_dock/platform/macos.rs`, using an exposed `ns_window` (make `traffic_lights::ns_window` `pub(crate)`) | `V/gpui-pre-macos/src/window.rs`: implement `set_input_region` for macOS (a rect list drives `ignoresMouseEvents` from tracked mouse position, the tracking area is added at `:1528`); `V/gpui-pre/src/platform.rs:1336` (doc update), `V/gpui-pre/src/window.rs:2574` (doc: no longer Wayland only) |
| Reduce motion from the OS | an observer in `platform/macos.rs` calling `App::set_reduce_motion` (10.2) | `V/gpui-pre-macos/src/platform.rs` (read `accessibilityDisplayShouldReduceMotion`, observe the workspace notification, next to the screen-parameters code at `:1415-1431`), a new `Platform` method `on_reduce_motion_change` in `V/gpui-pre/src/platform.rs`, and `V/gpui-pre/src/app.rs:1293-1301` to call `set_reduce_motion` itself; Linux and Windows get a no-op in `V/gpui-pre-linux/src/linux/platform.rs` and `V/gpui-pre-windows/src/platform.rs` |
| Dock never key (C9) | the fallback of 10.1: return key to the panel after each click | `V/gpui-pre/src/platform.rs` (`WindowOptions` field `can_become_key`, default `true`, next to `kind`, `:2520`), `V/gpui-pre-macos/src/window.rs` (keep the flag in the window state and read it in `canBecomeKeyWindow` instead of the constant `yes`, `:438-441`, `:2872-2874`; `NSPanel` has the same selector), `V/gpui-pre/src/window.rs` (pass the option when the window opens); other platforms ignore it |
| Screen-capture exclusion | `setSharingType` through the raw handle | `V/gpui-pre-macos/src/window.rs` (a `set_capture_hidden` implementation), `V/gpui-pre/src/platform.rs` (`PlatformWindow` default no-op method), `V/gpui-pre/src/window.rs` (public `Window` method) |
| Full-screen detection of another app | `CGWindowListCopyWindowInfo` in `platform/macos.rs` | `V/gpui-pre-macos/src/platform.rs` only if the result needs the platform run loop; otherwise none |
| Display events, uuid, visible bounds | already present (3.6) | none |
| Springs | already present (3.6) | none |

The `V/gpui-pre-apple` crate is shared Apple code; check whether the new method belongs there
rather than in `gpui-pre-macos` before editing. Every vendor change ships in its own commit with
a short note in the PR for the next vendor sync.

## 17. Phased plan

**Phase 0: spike** (section 14). Output: verdicts for items 1 to 6, the chosen click-through
mechanism, measured costs. Item 1, 2 or 6 failing stops the project until the owner decides.

**Phase 1: everything decided**, in this order, each a separate PR where possible:

1. `reduce_motion` from the OS (10.2). Independent and useful alone.
2. Pure logic with tests: `model`, `status`, `placement`, `displays`, `settings`, `motion`
   (Linux CI). No window yet.
3. Preferences, the Settings page with the Beta badge, the tray item (macOS).
4. The platform layer (`platform/macos.rs`, `stub.rs`) and the dock window with seats and badges,
   no animation.
5. `floating.rs`: `open_floating_at`, `dock_panel`, `open_chief_panel_at`, the close path and the
   ghost-frame open and close with its reduced-motion path (8.2), the failed signal and its
   acknowledgment (6.2.1), and the Esc close (8.3).
   The `can_become_key` vendor flag (16) and the `pulse` window exclusion (11.1) land before this step,
   each in its own commit.
6. Springs: appear, disappear, reorder, hover, press, drag release.
7. Hide-when-full-screen and hide-from-capture, if the spike passed them.
8. The manual checklist of 15.4 and the macOS-only tests.

Acceptance of phase 1: sections 1 and 15 hold, the spike's measured CPU numbers hold on the
release build, and nothing in the Quick Composer, tray hotkey or `floating.rs` default paths changed
in behavior.

**Phase 2:** auto-hide, edge strip, the neck (canvas), stretch with drag velocity, tuck animation,
temporary seats for a hidden Mono that needs the owner (requires the per-Mono hide from C3).

**Phase 3:** Windows and Linux platform layers (`platform/windows.rs`, `platform/linux.rs`),
including Wayland `set_input_region` where it already exists (3.6), X11 shaping, topmost handling,
and display events from the existing vendor crates.

## 18. Risks

| Risk | Impact | Mitigation |
|---|---|---|
| Click-through on a transparent Metal `NSPanel` is unreliable (the macOS window server consumes clicks on a non-ignoring window) | Dock blocks clicks to apps below | Spike item 1, choice among A, B, C; narrow window (C) removes the problem |
| Typing in the panel activates zptah or loses focus when the dock is clicked | Breaks the panel's "never raises the app" rule | Spike item 2; dock window never becomes key; reuse `activate_window` path of `floating.rs:671` |
| Animating the real panel size would relayout the chat every frame | Janky open animation | The real panel is never resized: the ghost frame grows instead (8.2); spike item 6; fade and translate only after the owner agrees |
| The ghost frame adds a window and per-frame work | Hitches during open and close | One reused ghost window drawing one rounded rect, `Rate::Smooth` lease only while animating, spike item 6 |
| The failed dot is noisy (transient provider errors) | Users ignore it | Cleared on open and on the next successful turn; stops never count (6.2.1) |
| Esc closes a dock panel while a turn runs | User thinks the turn was cancelled | The seat keeps its working animation; reopening shows the turn; the Stop button is unchanged (8.3) |
| `observe_displays` fires in bursts on wake or plug | Dock jumps | Debounce on a short timer and apply the last state |
| A dock over another app's full screen is intrusive | Annoys users | Hide-when-full-screen setting (default ON when detectable) |
| A permanently visible window leaks sensitive context | Privacy | D9: generic text only, no content fields in the model, capture-exclusion option |
| The dock keeps the pulse clock at full speed for the whole app | CPU regression when the main window is hidden | Window exclusion and own stride (11.1), test and spike measurement |
| A click on the dock steals key from the panel | Typed text lost | `can_become_key = false` flag, fallback of 10.1, spike item 2 criteria |
| Two docks (Dev and installed) overlap | Cosmetic, developer only | Dev default edge `left` (6.3) |
| Seat list diverges from the sidebar when a hide flag is added later | Confusing | One function builds the list (`build_presentation`); both surfaces call it |
| `set_reduce_motion` from the OS changes every animation | Visible change for some users | Own commit and PR note; it is the stated D4 requirement |
| Vendor patches conflict at the next vendor sync | Merge cost | Small, guarded, one commit each, listed in the PR |
| Dock leaves a window after a crash | Stuck overlay | The window belongs to the app process; it goes away with it; no helper process |

## 19. Open items

1. **O1. Spike verdicts** for items 1 to 6 (section 14); they decide the click-through mechanism, the
   menu mechanism (10.6), whether the ghost frame holds (8.2) and whether two settings exist.
2. **O2. Seats (C3). Decided 2026-12-02:** every Mono in the roster plus the Chief, except Monos
   hidden with the per-Mono switch (temporary seat while they need the owner); the dock is at most the work area's height and the seat column scrolls (6.1,
   6.1.1). Replaces the 12-seat cap and `+N`.
3. **O3. "Failed" signal (C5). Decided 2026-12-02:** the red dot ships in phase 1; definition,
   sources, clearing, priority, label and tests in 6.2.1 and 15.1.
4. **O4. Esc behavior (C4). Decided 2026-12-02:** Esc always closes a shown dock panel, also while
   the Mono runs, never stops the turn, and an Esc handled inside the panel does not also close it
   (8.3).
5. **O5. Drag gesture.** A grip, a long press, or a drag from any seat; the seat click must stay
   primary. Decide after the spike's click-through result.
6. **O6. Seat size** (44 px slot) and the exact spring values are starting points; tune on a device.
7. **O7. Release.** Whether the dock ships in the same release as the `reduce_motion` change, and
   how the Beta badge is retired.
8. **O8. Keyboard access inside the dock (6.3). Decided 2026-12-02:** no VoiceOver support and no
   arrow-key navigation in the dock, in any phase; keyboard access stays the per-Mono hotkeys.
9. **O9. The panel's "grows out" look (8.2). Decided 2026-12-02:** the ghost frame is the phase 1
   design; fade and translate is the reduced-motion path, and the fallback only if spike item 6
   fails, after asking the owner.
