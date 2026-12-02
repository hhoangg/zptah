# Agent Dock: an always-visible edge dock for the Monos - design

Status: design spec for review, not scheduled. Date: 2026-12-02. Native app only (macOS in phase 1).
Source: planning session 2026-12-02 and the owner's decisions D1 to D10 below, all final. No code.
`file:line` citations are of `main` at `e4d3365a`. Abbreviations: `GPUI` =
`crates/monocode-gpui/src`, `CORE` = `crates/monocode-core/src`, `V` = `vendor/`.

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
| D2 | Seats are exactly the Mono list of the sidebar, in the same order. A Mono hidden in the sidebar is hidden in the dock. The Chief is first when enabled. No separate seat management. Fixed cap of 12 seats; the rest collapse into a `+N` button that opens the main window. |
| D3 | Click a seat: that Mono's floating panel opens, growing out of the seat toward the screen centre. One panel at a time from the dock: another seat switches, the open seat again or Esc closes. The panel stays open when the user clicks elsewhere (as today). The Chief seat opens the Chief chat the same way. Hover: Mono name and a generic one-line status. Right click: small menu "Open in main window", "Hide dock", "Dock settings". No quick actions on the avatar. |
| D4 | Status and badges: idle = still with an occasional blink; working = the existing working animation; waiting for you (question, approval card, session needs input from #148) = slow amber glow ring and "!" badge; failed = red dot; usage limit = dimmed and clock badge; unread replies = count badge; the Chief = count of commands waiting for Send. Priority: waiting > failed > limit > unread. No new sounds or system notifications. Respect macOS "Reduce motion" (no hop, no pulsing ring, static badges only): wire `reduce_motion` to the OS. |
| D5 | macOS only in phase 1: an overlay floating outside the app. On Windows and Linux the setting is hidden. The platform window layer is isolated so Windows and Linux can be added later without touching the UI. Settings > Agent Dock carries the existing `BetaBadge`. |
| D6 | ONE dock at a time. Display: "Follow the main window" (default; the display holding the main zptah window, moving with it and following resize and full screen), "Main display", or "A specific display" from the list. No "all displays". An unplugged chosen display falls back to the main window's display. Edge left or right (default right), inside the work area. Drag along the edge; offset 0..1 saved per display, recognized again by bounds when a display returns with a new id. Size 70 to 140 percent (default 100). Auto-hide and edge strip are phase 2. Toggle: "Show/Hide Agent Dock" in the tray menu next to Quick Composer; no new hotkey. Shown on all Spaces like the floating panel; hides while another app is full screen (setting) and returns after. |
| D7 | Phase 1 animation with GPUI springs (openbot constants as reference): seat appear (WOBBLY 210/13) and disappear (scale to 0); reorder slides seats with a spring; hover scale 1.06, press 0.92, 160 ms; the panel grows out of the seat (open 190/19, close 280/33), content fades in after 86 percent progress; drag follows the pointer with a light spring on release; avatars: existing working animation, idle blink, waiting glow. Dropped (not possible in GPUI): blur, goo, mask fade. Phase 2: the "neck" between panel and seat (canvas), stretch with drag velocity, tuck for auto-hide, edge strip waves. |
| D8 | Settings > Agent Dock (Beta): Show Agent Dock (default OFF after updating), Display, Edge, Size slider 70 to 140, "Hide when an app is full screen" (default ON, only if the spike shows it can be detected), "Hide from screen sharing and screenshots" (default OFF, only if the spike shows it works), Reset position, and a line saying seats follow the sidebar's Mono list, with a link to manage Monos. The 12 seat cap is a constant. |
| D9 | Privacy: hover shows only the Mono name and a generic status ("Working", "Waiting for you", "Error", "Usage limit reached"), never a task title, question text or error text. The capture exclusion applies to the dock only; the existing floating panel is unchanged. |
| D10 | Performance, spike, phases, tests as in sections 11 to 15. No frames when nothing animates; no window when the dock is off. Phase 0 spike must pass first. |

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
  close the panel.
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
- **There is no per-Mono "hidden in the sidebar" flag.** The `Mono` struct (`CORE/mono.rs:53-119`)
  has none. See contradiction C3.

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
decision. Three need the owner's confirmation and stay open in section 19: C3 (O2), C5 (O3) and C4
(O4), each with a recommended default marked "recommended, awaiting owner". The rest (C1, C2, C6 to
C10) are resolved in this spec and need no owner input.

- **C1. Display changes need no polling.** The research said GPUI has no display add/remove event. It
  has one (`observe_displays`, 3.6). The dock subscribes to it; a slow poll of `cx.displays()` is
  only a safety net. Also `PlatformDisplay::uuid()` is a stable id, so per-display offsets key by
  uuid first and by bounds second (section 7.4).
- **C2. `reduce_motion` exists but is never fed by the OS.** The work is not a new GPUI concept; it
  is one OS read plus one observer that calls `set_reduce_motion` (section 10.2). It also benefits
  every other animation in the app, so it is a separate, small, reviewed change.
- **C3. "Hidden in the sidebar" has no data.** The rail has no per-Mono hidden flag. The only
  filters are the project filter of the inset layout and the global `prefs.monos` switch (3.4).
  Proposal (section 6.1): the dock's seat list is `Roster.monos` in roster order (the rail's
  "every Mono" view), plus the Chief; the dock hides entirely while `prefs.monos` is off; the
  project filter does not apply because the dock is not project-scoped. If the owner adds a
  per-Mono hide later, the dock follows it through the same function. Open item O2 (recommended,
  awaiting owner).
- **C4. The floating panel's Esc stops a turn, and the panel has fixed placement.** D3 says Esc
  closes the open dock panel and the panel grows out of the seat. Today Esc means "stop the running
  turn" (3.3) and `open_floating` always places at the top right of the primary display. Section 8
  adds a placement parameter to `open_floating` and gives the dock a close path that does not change
  Esc for a panel opened any other way. Proposal for Esc: a panel opened from the dock closes on Esc
  only when no turn is running; while a turn runs Esc keeps stopping it (no surprise cancel).
  Open item O4 (recommended, awaiting owner).
- **C5. The status model has no "failed" and merges waiting with the usage limit.** `mono_status`
  returns `"needs-you"` for both approvals/questions and `usage_limit` (3.5), and has no failed
  value. D4 needs five distinct states. The dock derives its own state from the same fields
  (section 6.2), and does not change `mono_status`, which the rail and the avatar still use.
  "Failed" needs a signal that does not exist yet: open item O3 (recommended, awaiting owner).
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
                                  |                      [seat  +N  ]|
                                  +---------------------------------+
```

The dock is one transparent, non-activating window per app, as tall as its seats, pinned to the
chosen edge of the chosen display's work area. Each seat is a circle with the Mono's avatar and
badges. The window is wider than the seats only while a panel is growing or open, so that the
panel's own window can attach to it (section 8.2). It never takes focus from another app.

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
| `view.rs` | the GPUI view: seats, glow ring, badges, hover card, `+N`, context menu | via GPUI tests |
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
    OpenMainWindow(Option<SeatId>), // right click item, and the +N button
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

`build_presentation(inputs: &[SeatInput], chief: Option<SeatInput>, cap: usize) -> DockPresentation`
is a pure function. `SeatInput` is plain data (id, name, mascot, color, and the flags of 6.2), filled
by the controller from `Roster` and the live conversations. Rules:

1. Seats are `chief` (if the Chief is on), then `Roster.monos` in order. The Chief counts toward
   the cap.
2. At most `SEAT_CAP = 12` seats show. With more, 11 seats and a `+N` button show
   (`N = total - 11`), so the column is never taller than 12 slots. `+N` opens the main window.
3. Nothing shows while `prefs.monos` is off (C3), or when there are no seats (see 6.3 for what
   the user is told).
4. When the order of `Roster.monos` changes, the presentation changes order and the view animates
   the move (section 9).

### 6.2 Status and badge

The dock reads these per Mono, from the live `Conversation` where one exists:

| Flag | Source today |
|---|---|
| `waiting` | `needs_approval()` (`conversation.rs:471`) or a Mono-started session needing input (`question_api.rs:84`, `needs_input.rs:12`) |
| `failed` | **new signal, open item O3** |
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

### 6.3 Accessibility, strings and edge cases

- **VoiceOver.** Each seat is a button (`Role::Button`) with an `aria_label` of "Name, status",
  and, with unread replies, "Name, status, N new replies", the same shape the rail builds today
  (`GPUI/monos/mod.rs:2014-2022`, the label string). The status is the generic string of 6.2, so
  VoiceOver never reads private text. The `+N` button reads "N more Monos, open main window". The
  VoiceOver press action works on a window that cannot become key.
- **Keyboard.** A window that never becomes key (C9) cannot take arrow keys or Enter. Phase 1 keyboard
  access is therefore the existing per-Mono shortcuts (`GPUI/monos/hotkeys.rs`, which assign digits to
  Monos) plus the VoiceOver press. Arrow-key navigation inside the dock needs a key dock and is open
  item O8 (recommended: phase 2, awaiting owner).
- **Strings.** The app has no localization framework (no i18n or gettext dependency in
  `crates/monocode-gpui`; its UI strings are English literals). The dock keeps every user-visible
  string (the four status texts, the three menu items, labels, Settings copy) in one module so a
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
`seats * slot + padding`, scaled by `size_percent / 100`, clamped to the work area. The vertical
position is `offset * (work_height - dock_height)`, clamped, with `offset` in `0..=1` (default
`0.5`). The x position is the work area's edge. Seat and slot sizes are in section 9.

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
`Placement::Dock { display, anchor: Point, toward: Edge }` positions the `WIDTH x HEIGHT` panel next
to the seat, inside the work area, on the side of the dock facing the screen centre. Bounds come from
the pure `placement::panel_rect`. The `Floating` view and its window options (`window_min_size`
370 by 420, resizable, `floating.rs:697`, `floating_panel(window, true)`) are unchanged.

### 8.2 "Grows out of the seat"

A panel cannot be sized from a 36 px seat: it has a minimum size of 370 by 420
(`floating.rs:697`) and is resizable. Also GPUI lays a window's content out against the window size, so
animating the real panel's size would relayout the whole conversation every frame, a cost the code
already warns about (`floating.rs:584-587`, one chat measured in two windows relayouts against each
other). So the real panel's size is **never animated**.

- **Default (phase 1): fade and translate.** The panel opens at its final size and final place with
  its alpha at 0 and its origin offset by about 24 px toward the seat, then moves to its place and
  fades to 1 with the open spring (190/19), and the reverse with the close spring (280/33). The
  content fade-in after 86 percent progress (D7) is kept. Only the window origin and alpha change per
  frame (`setFrameOrigin` and `alphaValue`, no relayout). The min size is respected because the size
  does not change.
- **Upgrade (after the spike): a ghost frame.** A separate lightweight window, with no chat inside (a
  rounded rectangle in the panel's colors), grows from the seat's rect to the panel's rect with the
  same springs; when it reaches 100 percent, the real panel is shown in place, and the ghost fades
  out. Only the ghost changes size, and it has no conversation to relayout, so its min size is not
  limited by the panel's. This restores "grows out of the seat" (D3, D7) without relayout, at the
  price of a second window during the 300 ms of the animation. It is built only if the spike shows
  the ghost frame smooth and the default's look too plain.
- The spike measures, on a real conversation with a long transcript: the chat relayout cost per frame
  if the panel's size were animated (to document why it is not), the cost per frame of
  fade-and-translate, and the cost per frame of the ghost frame.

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

**Esc.** Per C4 and O4 (recommended, awaiting owner): a panel that `dock_panel` points to closes on
Esc when no turn is running; otherwise Esc keeps stopping the turn. The close is added to the
existing root `on_key_down` listener (`floating.rs:451-455`), which runs in the bubble phase after the
children, and acts **only when the key was not handled inside**. Popovers bind Escape to a `Cancel`
action (`GPUI/popover.rs:852`) and stop propagation of what they consume (`:828`, `:1910`, `:1921`).
Whether the root listener still sees an Escape that a popover or an autocomplete already consumed
is not established by reading the code, so the implementation first adds a failing test for it and
then makes the close conditional on a "handled" signal (an `esc_consumed` flag the popover and
autocomplete set, or a check that no popover is open). The panel neither stops nor closes when the
key was consumed. Tests: Esc with an open popover (the popover closes, the panel stays) and with an
open autocomplete.

**Window order.** The dock sits at level 24 and every panel and the Quick Composer at 25 (C7), so a
click on the dock can never order the dock above a panel, and the Quick Composer always stays above
the dock. Belt and braces: after every dock click the dock panel gets `orderFront`. Within level 25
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
| Panel open | spring 190/19 | fade and translate by default, ghost frame growth as upgrade (8.2) |
| Panel close | spring 280/33 | |
| Panel content | fade in after 86 percent progress | |
| Drag release | light spring (about 300/30, from openbot's follow spring, tune) | |
| Working avatar | existing: `Rate::Half`, swap about 333 ms, hop `0.9` | reuse `avatar()` |
| Waiting ring | slow amber pulse, one period about 2.4 s | canvas ring, not a lease at `Smooth` |
| Idle blink | about 150 ms every 5.2 s | one-shot timer (C6) |

Seat geometry: a 44 px slot with a 36 px avatar at 100 percent (the avatar is a square canvas,
`avatar.rs:184`, scaled by the size setting). Pixel art is crisp at any integer multiple; the dock
chooses sizes so the 16-unit grid lands on whole pixels where it can.

Dropped (D7): blur, goo, mask fade. Phase 2: neck (canvas path between panel and seat), stretch with
drag velocity (reference constants `STRETCH_FOLLOW` 300/30, `TUCK` 260/22, `MAX_STRETCH` 14,
`STRETCH_PER_SPEED` 9, `TUCK_DISTANCE` 96, ideas only), tuck for auto-hide, edge strip waves.

Under `reduce_motion` (section 10.2): no hop, no pulsing ring, no springs (state changes jump to
their end value), no blink; badges draw statically. This follows `pulse::request` returning `false`
(3.5) and `with_spring`'s reduced path (3.6).

## 10. Platform window layer (macOS)

### 10.1 The window

One `WindowKind::PopUp` window, `titlebar: None`, `is_resizable: false`, `is_minimizable: false`,
`window_background: Transparent` (not `window_backdrop`, 3.1), `display_id` of the resolved display,
app id `app.zptah.desktop.agent-dock`. After opening, `configure` applies what
`traffic_lights::floating_panel` does (then sets level 24 instead of 25, `CanJoinAllSpaces | FullScreenAuxiliary |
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
  it does, A and B are not needed. The window is then `seat_width x column_height`, and the `+N`
  and hover card are drawn inside it or in a short-lived second window.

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
  - A test (Linux, in `pulse.rs`, which already has `real_focus` hooks for it): with the main window
    hidden and an excluded visible window, a non-dock lease still gets `BACKGROUND_STRIDE`, and a
    dock lease gets its own. A second test: with no dock window, the strides are unchanged
    (regression guard). The spike adds a CPU measurement (14): main window hidden, 3 spinners or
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
`SEAT_CAP = 12` is a constant (D8). Out-of-range values are clamped on read. The tray menu item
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
| 1 | Click-through | Clicks on empty dock areas reach the app below instantly and without jank; hover, click and drag on seats keep working; stable for 30 minutes with the transparent Metal layer; compare A, B, C of 10.3 and pick one | **Stop and ask the owner** |
| 2 | Typing in a panel without activating zptah, dock and panel both open, and a dock that is never key | With another app frontmost, click a seat, type in the opened panel, and the other app stays frontmost and zptah is not activated; no keystroke goes to the other app. **The dock never becomes key (C9):** after clicking a seat, `NSApp.keyWindow` is the panel and not the dock, at every moment, also on a second click on another seat and while the panel animates; the first key typed right after the click reaches the panel (none lost); with the vendor `can_become_key = false` flag and, separately, with the app-side fallback of 10.1, so the verdict says which one is needed; mouse events still reach a non-key dock when another app is frontmost; the panel's open animation (8.2) does not break key status | **Stop and ask the owner** |
| 3 | Display tracking | The dock follows the main window across displays, resize and full screen; unplug the chosen display: dock moves to the main window's display; plug it back (new id): dock returns to the saved offset by uuid or bounds; Spaces and sleep/wake keep it | Fix in the design; re-run |
| 4 | Full-screen detection | Detect another app's full screen on the dock's display and the return, with no new permission prompt | Drop the setting and its default (D8); feature continues |
| 5 | Capture exclusion | The dock is absent from a system screenshot and a screen-share, and present on screen; toggling works live | Drop the setting (D8); feature continues |

Also measured and written down: the cost per frame of the panel open animations of 8.2 (chat
relayout if the real panel were resized, fade and translate, ghost frame), the idle CPU of 12 idle
seats with blink (11.2), the working-animation CPU with 12 working seats, and **the clock regression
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
- **Hover text**: for every state the string is one of the four generic strings; a property test
  that no `SeatInput` field can reach it (compile-time: the function takes `DockState`, not the input).
- **Seat list** (`model.rs`): sidebar order preserved, Chief first and counted, exactly 12 shows 12
  and no `+N`, 13 shows 11 plus `+2`, 0 shows nothing, `prefs.monos` off shows nothing, a reorder
  produces the new order.
- **Settings persistence** (`settings.rs`): defaults on an old preferences blob (off, right, 100,
  true, false), clamping of size, round-trip of offsets.
- **Actions**: `DockAction` handling with a fake controller (open, switch, close-on-reclick, `+N`).
- **Panel ownership** (`GPUI/monos`, GPUI tests on Linux, with `set_reduce_motion(true)`):
  - flow 1: seat A then seat B opens exactly one dock panel (same `WindowHandle`, one `Floating`
    shown by the dock), and `dock_panel` is stored;
  - flow 2: a Mono open in a tray panel P, then its seat: P is focused and not moved, the dock panel
    (if it showed another Mono) is hidden, no second window shows that Mono (`floating_shows` holds);
  - flow 3: the tray opens a Mono that the dock panel shows: the dock panel is brought back in place;
  - flow 4: the tray path never takes `dock_panel` as a hidden panel to reuse for another Mono;
  - `open_chief_panel_at` clears `queue_shown` and syncs the cards (the same assertions as the
    existing `open_chief_panel` tests), and `open_chief_panel` is unchanged;
  - Esc: with an open popover or autocomplete the popover closes and the panel stays; with no popover
    and no running turn a dock panel closes; with a running turn Esc stops it and the panel stays.
- **Pulse isolation** (`pulse.rs`): the two tests of 11.1.
- **Display key** (`displays.rs`): a `DisplayKey` with no uuid matches by bounds; a saved
  `specific` choice survives a display that comes back with a new id.
- **Accessibility labels** (`view.rs`): "Name, Waiting for you", "Name, Working, 2 new replies".

### 15.2 GPUI view tests (Linux)

Using `gpui::test`. The dock's view tests call `cx.set_reduce_motion(true)` themselves, as most
view tests in the crate do (a few tests set it to `false` on purpose to test animation, for example
`GPUI/pulse.rs:528`): seats render for a presentation, badge selectors exist, the right-click menu has the three
items, hover shows the generic text only. Selectors use `debug_selector` like `beta_badge`.

### 15.3 macOS-only tests

Marked `#[cfg_attr(not(target_os = "macos"), ignore = "<reason>")]` (CLAUDE.md, "Keep tests
Linux-portable"). Reasons, each specific: "needs AppKit NSWindow", "needs NSScreen". Cases:
`configure` sets level 24 and the Spaces behavior; `canBecomeKeyWindow` is `NO` for the dock and
`YES` for a panel; `pulse` ignores the dock window for `app_visible`; `sharingType` is `none` when requested;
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
10. 12 Monos and 13 Monos: cap and `+N`. Reorder in the sidebar: seats slide.
11. Idle for 10 minutes with 12 idle seats: Activity Monitor shows near 0 percent CPU.
12. Quick Composer from the tray and the hotkey: unchanged, and always above the dock.
13. Open a Mono from the tray, then click its seat: that panel is focused, not moved. Click another
    seat: only one dock panel exists.
14. VoiceOver on: each seat reads "Name, status", `+N` reads its label, the press action opens the
    panel. The dock with 0 Monos has no window and Settings says why.
15. Relaunch with the dock on: it comes back; hide it from the right-click menu and relaunch: it stays
    hidden.
16. Hide the main window (close to tray) with a few Monos working: Activity Monitor CPU is the same
    as with the dock off.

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

**Phase 0: spike** (section 14). Output: verdicts for items 1 to 5, the chosen click-through
mechanism, measured costs. Item 1 or 2 failing stops the project until the owner decides.

**Phase 1: everything decided**, in this order, each a separate PR where possible:

1. `reduce_motion` from the OS (10.2). Independent and useful alone.
2. Pure logic with tests: `model`, `status`, `placement`, `displays`, `settings`, `motion`
   (Linux CI). No window yet.
3. Preferences, the Settings page with the Beta badge, the tray item (macOS).
4. The platform layer (`platform/macos.rs`, `stub.rs`) and the dock window with seats and badges,
   no animation.
5. `floating.rs`: `open_floating_at`, `dock_panel`, `open_chief_panel_at`, the close path and the
   panel fade-and-translate open (8). The ghost frame only if the spike asks for it.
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
| Animating the real panel size would relayout the chat every frame | Janky open animation | The real panel is never resized: fade and translate by default, ghost frame as upgrade (8.2); measured in the spike |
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

1. **O1. Spike verdicts** for items 1 to 5 (section 14); they decide the click-through mechanism and
   whether two settings exist.
2. **O2. Per-Mono hide in the sidebar (C3).** Not present in the code. **Recommended, awaiting
   owner:** for phase 1 the seat list is all `Roster.monos` in roster order plus the Chief, and the
   dock is hidden when `prefs.monos` is off. Confirm, or specify where the hide flag should live.
3. **O3. "Failed" signal (C5).** No Conversation field says "the last turn failed". Needs a small
   definition (last turn ended in an error and the user has not looked since, clearing on open or
   next send) and a place to hold it, before the red dot can be built. **Recommended, awaiting
   owner:** phase 1 ships the dock without the red dot, with the other four states, and the failed
   state is added when the owner defines the signal (the priority table and the badge are already in
   place, so it is one input flag).
4. **O4. Esc behavior (C4).** **Recommended, awaiting owner:** a dock panel closes on Esc only when
   no turn is running and the key was not handled inside the panel (8.3); while a turn runs Esc keeps
   stopping it.
5. **O5. Drag gesture.** A grip, a long press, or a drag from any seat; the seat click must stay
   primary. Decide after the spike's click-through result.
6. **O6. Seat size** (44 px slot) and the exact spring values are starting points; tune on a device.
7. **O7. Release.** Whether the dock ships in the same release as the `reduce_motion` change, and
   how the Beta badge is retired.
8. **O8. Keyboard access inside the dock (6.3).** Arrow keys and Enter need a key dock, which C9
   forbids in phase 1. **Recommended, awaiting owner:** phase 1 relies on the existing per-Mono
   shortcuts and the VoiceOver press; arrow navigation in phase 2.
9. **O9. The panel's "grows out" look (8.2).** Fade and translate is the phase 1 default; the ghost
   frame is built if the spike passes it and the owner finds the default too plain.
