# Split `monocode-gpui` into several crates - plan

Status: spec only, approved by the owner for phases 0 to 5. **No implementation starts until the
owner says so.** Phases 6 to 8 are decided after phase 5 is measured. Date: 2026-12-05. Native app
only. No code in this PR.
Measured on `origin/main` of 2026-12-05 (`0559fbf6`). Abbreviations: `GPUI` = `crates/monocode-gpui/src`,
`CORE` = `crates/monocode-core/src`. Build numbers come from the build-performance investigation of
2026-12-05 (local measurement log kept outside the repo, commit `cf239c6a`, M1 Pro, profile
`native-dev`); "report item N" refers to its recommendation table.

## Owner decisions (2026-12-05)

| # | Decision |
|---|---|
| D1 | Crate names are `zptah-*`, in `crates/` next to the others (easier for the later rename). |
| D2 | The `mobile-link` FFI (staticlib/cdylib for the removed Expo app) is no longer used. Phase 0 deletes it; no wrapper crate. |
| D3 | Stop after phase 5, measure, then decide on phases 6 to 8. |
| D4 | Spec only for now; no implementation until the owner says so. |
| D5 | The "After every merge from upstream" rules are removed from CLAUDE.md (done in the PR of this spec). Upstream merges do not resume, so move PRs need not stay merge-compatible with upstream. |

## Why now

`monocode-gpui` is one bin crate of about 509k lines (about 197k of them tests). Every edit, even a
one-line change in a 31-line leaf module, reruns the frontend and codegen of the whole crate:

| Step after a one-line edit | Today |
|---|---|
| `cargo ncheck --bin` | 5.4 s |
| `cargo nbuild --bin` | 10.3 s (23-24 s when `monocode-core` is rebuilt cross-wise, report item 4) |
| `cargo nclippy --all-targets` | 19 s (check 7.6 s and check-test 18.4 s in parallel) |
| `cargo ntest --no-run` | 27-45 s (bin test 26-33 s plus the plain bin 14-17 s) |
| Cold `ntest --no-run` critical path | `monocode-gpui` bin test alone 186 s of 238 s |
| Cold `nbuild` | `monocode-gpui` bin alone 51 s, starting only after `monocode-core` (126 s) |

The obstacle was upstream: a fork that merges upstream every week cannot carry a crate split,
because every merge would conflict on every moved file. The owner no longer merges upstream, so
that cost is gone and the split is now worth doing. Report items 4 (mobile-link crate types) and 8
(`lib.rs` plus a thin `main.rs`) are the first steps of this plan.

## What the module graph looks like

Method: a scratch script (not committed) walked every `.rs` file under `GPUI`, attributed it to
its top-level module (`src/x.rs` or `src/x/**`) and counted references to other top-level modules
through `crate::x`, `crate::{x, ...}` and `super::x` in top-level files. A second pass removed
`#[cfg(test)]` blocks and `*test*` files to get the production graph. It is textual, so it misses
glob imports through intermediate re-exports and counts a doc link as a reference; the numbers are
good for planning, not as a proof. Phase 1 turns the same idea into a checked script.

Findings:

- 132 top-level modules. With tests, **88 of them (493k lines) form one strongly connected
  component**: from almost any module you can reach almost any other. Without tests it is still
  88 modules (301k production lines). There is no layering today, only a hairball.
- The hubs by incoming edges: `input` (36 modules use it), `popover` (36), `settings` (31),
  `runtime` (23), `right_panel` (23), `modal` (18), `transcript` (16), `shell` (14).
- The cycle is held together by **few, thin back-edges**. With the target layering below, only
  **51 module pairs and 170 production references** point upward. About 110 of the 170 are
  `settings::Preferences`, `settings::widgets::{primary,secondary}_button`,
  `settings::ModelChoice` and `settings::Section`, which are data and small widgets that sit in the
  wrong module, not real dependencies on the Settings pages.
- Tests add more upward edges than production: test helpers live in high modules and are used
  from low ones (`shell::surface_tests::NoClis` 22 uses, `monos::tests::set_probes`,
  `monos::cloud_tests::*`), and about 21k lines of tests outside `shell/` build a whole `Shell`
  (largest: `monos/tests.rs` 7.6k, `monos/cloud_tests.rs` 1.7k, `monos/peer_*_tests.rs` 4.7k,
  `settings/layout_tests.rs` 1k, `workflows/schedule/tests.rs` 0.9k).
- `mobile/` is Shell code in another folder: its files `use crate::shell::Shell` and operate on it.
  It belongs to the shell crate.
- Rust forbids inherent `impl Shell` outside the crate that defines `Shell`. Today every
  `impl Shell` block is already under `shell/` (`shell.rs` declares about 100 submodules that
  extend it), so the shell crate stays one unit; it is not split further in this plan.
- No `macro_rules!` crosses modules (one local macro in `shell/shortcuts.rs`), no
  `#[macro_use]`. Assets: `assets.rs` has 170 `include_bytes!`/`include_str!`, about 30 more
  sit elsewhere (`../assets` paths in `theme.rs`, `syntax.rs`, `file_icons.rs`,
  `editor_analysis.rs`, `arcade.rs`, `composer_runner.rs`, `file_editor/media.rs`, ...), and 9
  sites use `env!("CARGO_MANIFEST_DIR")` (5 reach `crates/monocode-gpui/assets`, 4 scan sources or
  resolve the repo root). All of these change when their file moves to another crate.
- `build.rs` sets `MONOCODE_NATIVE_VERSION` for this crate only; `notifications/updater.rs:63-70`
  reads it with `option_env!`, and `settings/pages/import.rs:119` and `shell/mobile_peer.rs:338`
  read `CARGO_PKG_VERSION`. A moved reader needs the variable in its own crate.
- Two checks scan only `crates/monocode-gpui/src`: `crate_sources` in `shell/surface_tests.rs`
  (about lines 344-390) and `scripts/check-fork-branding.sh:34`.
- The crate root (`main.rs`, 775 lines) owns `quit`, `restart`, `data_dir` and the `Quit` action.
  The module scan does not see these root items, and some users sit low: `crate::data_dir` in
  `sound.rs:12` (base) and `project_settings.rs:274,596` (widgets), `crate::quit` in
  `notifications/updater.rs:318,405,408` (conversation) and `monos/mod.rs:524,535`. Cut B0 below
  handles them.
- GPUI registers actions through `inventory` (`vendor/gpui-pre/src/action.rs:283`). Actions keep
  working across crates as long as the defining crate is linked, but see Risks.

Edit frequency, from the 696 commits touching `GPUI` since 2026-09-05 (a commit counts once per
target crate it touches): shell 406, conversation 341, monos 208, widgets 152, base 140,
settings 134, contributors 6. 411 of the 696 commits touch more than one target crate.

## Target crate layout

Lines are from the 2026-12-05 tree; "tests" counts `*test*` files and inline `mod tests` blocks.

```
                     monocode-gpui (bin: main.rs only)
                                 |
                          zptah-shell  (shell, mobile, app_menu, quick_open, app wiring)
                         /     |      \
              zptah-settings   |       \
                    |          |        \
               zptah-monos ----+         zptah-contributors
                    |                       |
            zptah-conversation              |
                    |                       |
              zptah-widgets ----------------+
                    |
               zptah-base
                    |
      monocode-core, gpui-pre (vendored), crates.io
```

| Crate | Modules (top-level, today's names) | Lines (tests) | Edits / 696 |
|---|---|---|---|
| `zptah-base` | Design system and primitives: `theme`, `fonts`, `pulse`, `reveal`, `modal`, `popover`, `input`, `editor_analysis`, `editor_scrollbar`, `segmented`, badges and marks (`beta_badge`, `context_meter`, `goal_badge`, `cloud_mark`, `session_mark`, `phase_tile`, `tab_tile`, `tab_label`, `composer_box`, `response_actions`), motion (`*_motion`, `send_morph`, `os_reduce_motion`), `activity`, `file_icons`, `assets`, `image_memory`, `markdown_model`, `syntax`, `sound`, `drawer`, `cloud_dialog_ui`, `cloud_kit_ui`, `particle_text`, `arcade`, `traffic_lights`, `frame_log`, `gpu_trim`, `window_state`, `global_hotkey`, `pane_layout`, `template_gallery`; non-UI state: `runtime`, `git_cache`, `remote_cache`, `fs_watch`, `cloud_presets`, `cloud_checks`, `panel_root`, `git_gate`, `git_graph`, `perf_switch`, `fixtures`; plus the moved-down **preferences model** (new module `prefs`, see B1) | 35k (10k) | 140 + 77 |
| `zptah-widgets` | Reusable views: `markdown`, `diagram_viewer`, `visuals`, `ink_field`, `file_editor`, `editor_syntax`, `file_links`, `file_preview`, `image_lightbox`, `diff_view`, `terminal`, `fix_terminal`, `git_status`, `changes`, `review`, `history`, `explorer`, `project_search`, `cloud_start_view`, `git_picker`, `worktree_switcher`, `questions`, `session_review`, `right_panel`, `project_tabs`, `codespace_pane`, `project_settings`, `project_background`, `project_theme`, `cli_auth`, `resource_pressure`, `git_credential_panel` | 51k (13k) | 152 |
| `zptah-contributors` | `contributors` | 25k (12k) | 6 |
| `zptah-conversation` | `transcript`, `conversation`, `composer_completion`, `composer_runner`, `attachment_tray`, `tui_session`, `cloud_wake`, `cloud_move_dialog`, `cloud_actions`, `accounts`, `notifications`, `pickers`, `workspace`, `quick_composer`, `emoji_library`, `sectioned_dialog`, `usage_footer`, `inbox`, `today`, `notes`, `search`, `document_lightbox` | 114k (34k) | 341 |
| `zptah-monos` | `monos`, `agent_dock`, `workflows` | 124k (60k) | 208 |
| `zptah-settings` | `settings` (pages and view), `cloud_settings`, `cloud_workspaces_dialog`, `git_identity_settings` | 38k (11k) | 134 |
| `zptah-shell` | `shell`, `mobile`, `app_menu`, `quick_open`, the app wiring from today's `main.rs` (`run`, `quit`, `restart`, `data_dir`), the macOS-only and debug modules (`hang_watchdog`, `memory_log`, `native_log`, `app_log`, `ardia_platform`, `dev_reload`) and the cross-cutting test modules (`frame_loop_tests`, `mouse_exit_tests`, `wheel_glide_tests`, `metal_tests`) | 120k (57k) | 406 |
| `monocode-gpui` (bin) | `main.rs`: global allocator and `fn main() { zptah_shell::run() }` | < 50 | - |

Notes on the layout:

- **The package and binary name `monocode-gpui` stay.** Release scripts, the macOS bundle
  (`CFBundleExecutable`), `scripts/package-native*.mjs`, `scripts/dev-native.mjs`,
  `scripts/worktrees-clean.mjs`, the nextest config and the CLI path
  `/Applications/zptah.app/Contents/MacOS/monocode-gpui` depend on them. The workspace root and the
  `target/` dir stay in `crates/monocode-gpui`; the new crates are siblings
  (`crates/zptah-base`, ...) listed as members of `crates/monocode-gpui/Cargo.toml`, exactly as
  `../monocode-core` is today. `.cargo/config.toml` aliases keep working.
- **Few, large crates first.** Seven library crates, not thirty. Zed-style fine-grained crates can
  come later where a crate stays hot; each extra crate adds a test binary to link and a
  `Cargo.toml` to maintain.
- **Siblings where possible.** `zptah-contributors` hangs off `zptah-widgets` directly, so an edit
  in it rebuilds only itself, `zptah-shell` and the bin. `zptah-settings` sits above
  `zptah-monos` because the Settings pages for Monos, Chief and the Agent Dock read monos types
  (`settings -> monos` 18 references, `settings -> agent_dock` 8); phase 8 makes them siblings.
- **`zptah-conversation` stays big (114k).** It is the second most edited area. Splitting
  `transcript` (28k) and `today`/`inbox`/`notes` (22k) out of it is an optional phase 9, decided by
  the measurements of phase 6.
- The vendored `vendor/gpui-pre*` crates (about 156k lines) stay as they are: they are path
  patches, built once per feature set (`test-support` on or off) and shared by every new crate, so
  the split adds no gpui variants as long as each crate enables the same gpui features as today.
- `monocode-core` (427k lines, one lib) is out of scope. Its own split is a separate plan.

## How the cycles are broken

Rules used everywhere:

1. **Move data down, not code up.** A type or pure function used by a lower layer moves to the
   lowest crate that every user can see, and its old path keeps working through a re-export
   (`pub(crate) use crate::prefs::Preferences;` in `settings`), so upper-layer callers do not
   change in the same PR.
2. **Actions instead of calls for navigation.** A low view that wants to open something owned by
   a high one (Settings at a section, a Shell surface) dispatches a GPUI action defined in
   `zptah-base` (for example `OpenSettings(Section)`), and the high crate handles it. This is
   GPUI's existing pattern (`DismissMenu` is already an action).
3. **Traits or globals for real callbacks.** Where a low crate must ask a high one for data at
   runtime (Monos cards asking the Shell, the transcript rendering Mono cards), the low crate
   defines a small trait or a `Global` holding a function, and the high crate installs it at
   startup. Use this only where 1 and 2 do not fit; each one is listed below.
4. **No event bus.** GPUI already has entity events (`EventEmitter`, `cx.subscribe`) and actions.
   A new app-wide bus would hide dependencies instead of removing them.
5. **Orphan rule.** `impl Global for T`, `impl Render for T` and other foreign-trait impls move
   with `T`. A moved type takes its impls along.

The back-edges, grouped by the change that removes them (production references; test-only
references are handled in "How tests move"):

| # | Back-edge (from -> to) | Refs | Fix |
|---|---|---|---|
| B0 | `sound`, `project_settings` -> crate root `data_dir`; `notifications`, `monos` -> crate root `quit` (not in the 170, the module scan misses root items) | 7 | `data_dir` (and its two helpers) moves to base `paths`. `quit` and `restart` stay in the shell crate; low callers of `quit` call it through a base `app_control` Global that the root installs at startup (rule 3), not through the `Quit` action, whose handler asks about unsaved files and busy terminals. `restart` has no low caller. The checker also flags `crate::<root item>`. |
| B1 | `theme`, `input`, `editor_scrollbar`, `cloud_kit_ui`, `cloud_dialog_ui`, `file_editor`, `review`, `changes`, `tui_session`, `codespace_pane`, `project_theme`, `contributors`, `conversation`, `transcript`, `pickers`, `quick_composer`, `accounts`, `workspace`, `usage_footer`, `composer_completion`, `emoji_library`, `monos` -> `settings` | about 110 | New module `prefs` in the base layer holding `settings/preferences.rs`, `settings/palettes.rs`, `ModelChoice`, the `Section` enum and `settings/widgets.rs`'s `primary_button`/`secondary_button`. `Preferences` contains `agent_dock::settings::DockPrefs`, so that plain-data type moves to `prefs` too, with every `impl Preferences` block (also
`settings/notification_preferences.rs:54`). `settings` re-exports them. Opening Settings from below becomes the `OpenSettings(Section)` action. `apply_keybindings` and `command_shortcut` stay in `settings`; their two low callers move behind the action. |
| B2 | `theme` -> `tab_tile` (`tile_ink`, `tab_tile_inset`) | 2 | Constants move into `theme`. |
| B3 | `input` -> `file_editor::blame` (`State`, `Splice`, `diff_splices`, `TipRow`), `input` -> `right_panel` (`icon_action`), `visuals`/`contributors` -> `right_panel` (`tabular`, `spinner`) | 13 | The pure blame model moves to `input/blame_model.rs`; `icon_action`, `tabular`, `spinner` move to a base module `chrome`. |
| B4 | `runtime` -> `transcript::patch_perf`, `markdown` -> `transcript::selection::TextSelection`, `file_editor` -> `transcript` | 3 | `patch_perf` moves next to `perf_switch`; `TextSelection` moves to `markdown`. `file_editor` defines a `MarkdownPreview` global (a fn pointer that builds the preview view) and the transcript side installs it in `run` (rule 3). |
| B5 | `markdown` -> `file_editor::file_location`, `markdown` -> `file_preview::PreviewPath`, `file_links` -> `file_editor` | 3 | `file_location` (pure) moves to `file_links`; `PreviewPath` is already an action, its definition moves to base. |
| B6 | `search`, `notifications`, `emoji_library`, `cloud_start_view`, `transcript`, `conversation`, `settings` -> `shell` (`DismissMenu`, `NewTerminalHome`, `titlebar_drag_area`, `client_controls_width`, `corner_controls_width`, `live_elapsed`, `CLOUD_ARCHIVING`) | 14 | Actions and window-chrome helpers move to base `chrome`; `live_elapsed` (a formatter) and `CLOUD_ARCHIVING` (a string) move to base. |
| B7 | `codespace_pane` -> `cloud_start_view`, `codespace_pane` -> `shell`, `tui_session` -> `accounts`, `project_search` -> `shell` | 4 | Decided in 2c: `cloud_start_view` moved down to widgets (it only uses core and `chrome::live_elapsed`); `tui_session` moved up to conversation (only the shell uses it); `codespace_pane` stays in widgets (`right_panel` builds it); `project_search`'s `DismissMenu` moved to base `chrome`, keeping the `workspace` namespace; `live_elapsed` moved to `chrome`. |
| B8 | `conversation` -> `agent_dock::status::{LastTurn, last_turn_of}` | 3 | The status model (`agent_dock/status.rs`, pure) moves into `conversation`; `agent_dock` re-exports it. |
| B9 | `transcript`, `pickers`, `today`, `document_lightbox`, `conversation` -> `monos` (`avatar::avatar`, `avatar::avatar_fill`, `cards::{launch, render}`, `CHIEF_ID`, `color_picker::{ColorPicker, Picked, spectrum}` in `today/statuses.rs:20`, `html::Html` in `document_lightbox.rs:5`) | 10 | `monos/avatar.rs` (drawing only) and `CHIEF_ID` move to base; `monos/color_picker.rs` and `monos/html.rs` move to widgets (check their own imports first; if they reach up, move them in a cut PR of their own). Mono cards in the transcript use rule 3: `zptah-conversation` defines a `MonoCards` global (`launch`, `render` function pointers) that `zptah-monos` installs at startup. |
| B10 | `conversation` -> `cloud_settings` (3), `usage_footer` -> `cloud_workspaces_dialog` (2) | 5 | Open through actions (rule 2); the one shared type moves to `conversation`. |
| B11 | `mobile` -> `shell`, `conversation` -> `mobile` | 11 | `mobile` moves to the shell crate (it is Shell code); the 3 conversation calls into `mobile` become an action or move into `shell/mobile_*`. |
| B12 | `monos` -> `shell` (`Shell` in `cards.rs`, `MonoSession`, `FilesOutcome`, `ArchiveFailure`, `remote_update::Origin`, `Shell::mobile_project_id`, `mobile_peer`, `WaitingNotices`) and `workflows` -> `shell` | 16 | Plain types (`MonoSession`, `FilesOutcome`, `ArchiveFailure`, `Origin`, `WaitingNotices`) move to `zptah-conversation` or base; `mobile_project_id` is a pure function and moves to base; the remaining calls into a live `Shell` go through a `ShellAccess` trait object that `zptah-monos` defines and `zptah-shell` implements (rule 3). |
| B13 | `settings` -> `monos` (`hotkeys::COMMAND`, `chief_settings::ChiefSettings`), `settings` -> `agent_dock` (`settings`, `platform`, `display_infos`) | 26 | Phase 7 keeps `settings` above `monos`, so these are allowed then. Phase 8 moves the Monos, Chief and Agent Dock settings pages into `zptah-monos` and lets `zptah-settings` show them through a page registry. |
| B14 | `hang_watchdog` -> `native_log` | 1 | Both move to the shell crate together. |

## Build and test setup, and what changes

Today:

- One workspace rooted at `crates/monocode-gpui` (members `.` and `../monocode-core`), target dir
  `crates/monocode-gpui/target`, aliases `ncheck`, `nclippy`, `ntest`, `nbuild`, `nrun` with the
  `native-dev` profile (`opt-level = 0` and `debug = 0` for members, `opt-level = 1` for dependencies, line tables for the two workspace crates).
- `monocode-core` has a `test-support` feature, turned on by the gpui crate's dev-dependency.
  GPUI's `test-support` comes the same way, so `ntest` and `nbuild` always build two variants.
- `tests/review_wheel_tmp.rs` makes every `cargo test` also build the plain bin (report item 3).
- CI (`native.yml`): fmt, clippy `-p monocode-core -p monocode-gpui --all-targets`, one nextest
  archive `-p monocode-gpui` run in 3 shards, Windows `cargo check`. `native-macos.yml` and the
  npm scripts (`native:check`, `native:check:mac`, `native:test`) use the same `-p` lists.
- Tests: about 274 files use `TestAppContext`; each test runs in its own process under nextest
  (so `env::set_var` in `NoClis` is safe), locally with `--test-threads=1`.

Changes, introduced phase by phase:

- **Profiles.** `[profile.native-dev.package."*"]` (`opt-level = 1`) applies only to packages
  that are not workspace members, so a new member is already built at `opt-level = 0`. What it
  loses without its own override is `debug = "line-tables-only"`: the profile's `debug = 0` would
  drop file and line from panic backtraces. Every new crate therefore gets
  `[profile.native-dev.package.<name>] debug = "line-tables-only"`, as `monocode-core` has (the
  `opt-level = 0` line of `monocode-gpui` is redundant for members and need not be copied).
- **Build script data.** Each crate that reads `MONOCODE_NATIVE_VERSION` (the updater in
  `zptah-conversation`) gets a `build.rs` that emits it the same way as today's, or the value is
  passed down at runtime from the bin through a `Global`. Every new crate uses
  `version.workspace = true` so `CARGO_PKG_VERSION` stays the same value.
- **Source scans.** `crate_sources` in `shell/surface_tests.rs` and
  `scripts/check-fork-branding.sh` scan every `crates/zptah-*/src` too, from the first move on,
  otherwise their coverage shrinks silently.
- **`test-support` per crate.** Each library crate gets `test-support = []`. A test helper used
  by another crate's tests becomes `#[cfg(any(test, feature = "test-support"))] pub`. Each crate
  enables the features of the crates below it through its `[dev-dependencies]`, as the gpui crate
  does for core today.
- **Visibility.** Moved items used from an upper crate change from `pub(crate)` to `pub`
  (there are 4155 `pub(crate)` today; only the ones the compiler asks for change). Items used only
  inside their crate keep `pub(crate)`.
- **Assets.** `include_bytes!`/`include_str!` paths and the 9 `env!("CARGO_MANIFEST_DIR")` sites
  are rewritten when their file moves. The assets themselves stay in `crates/monocode-gpui/assets`
  (the packaging scripts copy licenses from there); moved code reaches them through
  `concat!(env!("CARGO_MANIFEST_DIR"), "/../monocode-gpui/assets/...")`, or `assets.rs` keeps one
  `ASSETS_DIR` const.
- **Command lists.** From the first extraction on, every **check, clippy and test** use of
  `-p monocode-gpui` in `native.yml`, `native-macos.yml`, `package.json` and the scripts that
  build test archives becomes `--workspace` (or an explicit list kept in one place). The nextest
  archive becomes `--workspace --exclude monocode-core`, still one archive and 3 shards.
  `scripts/native-release-macos-local.test.mjs` (about lines 1532-1540) asserts the exact archive
  commands and changes with them. The **release** builds (`cargo build -p monocode-gpui` in
  `native.yml` and `native-release-monoptah.yml`, and the local macOS release script) stay
  `-p monocode-gpui`: they build the bin, which pulls in the new crates.
- **Agent loop.** CLAUDE.md "Developing the native app" gets the per-crate loop: edit, then
  `cargo ncheck -p <crate>`; at the end `cargo nclippy -p <touched crates> --all-targets` and
  `cargo ntest -p <touched crate> <filter>`. Keep the same `-p` set for a whole task (switching
  sets cost 161 s in the measurement).

## Phases

Each phase is one or more PRs that keep `main` green on its own. A PR is either a **cut** PR
(changes code inside today's crate to remove back-edges, small diff, no moves) or a **move** PR
(moves files to a new crate, no logic change). Cuts and moves never mix in one PR, so a reviewer
can read a move PR with `git diff -M --color-moved` and see only paths, `pub` and `Cargo.toml`.

Effort is agent-days of implementation plus review, assuming one agent per phase.

| Phase | PRs | What | Effort |
|---|---|---|---|
| 0 | 1 | `mobile-link` rlib-only, FFI deleted (report item 4) | 0.25-0.5 d |
| 1 | 2 | `lib.rs` plus thin `main.rs` (report item 8), drop the integration test (item 3), the layer checker | 1-1.5 d |
| 2 | 3-4 | Cuts B0 to B5 and the base and widgets parts of B9 (base and widgets back-edges) | 2.5-3.5 d |
| 3 | 1 | Move: `zptah-base` | 1.5-2 d |
| 4 | 1 | Move: `zptah-widgets` | 1.5 d |
| 5 | 1 | Move: `zptah-contributors` | 0.5 d |
| 6 (after decision) | 3-4 | Cuts B6 to B11, then move `zptah-conversation` | 4-5 d |
| 7 (after decision) | 5 | Cut B12, move Shell-driven tests, then three separate moves: `zptah-monos`, `zptah-settings`, `zptah-shell` | 6-8 d |
| 8 (after decision) | 2 | Cut B13 (settings page registry), make `zptah-settings` a sibling of `zptah-monos` | 1.5-2 d |
| 9 | optional | Split `zptah-conversation` further, only if phase 6 numbers say so | 2-4 d |

Phases 0 to 5 (about 8 agent-days) are the approved scope (D3): cheap, low-risk, and they take
about 110k lines out of the hot crate. After phase 5 the measurements of "How to measure" go to
the owner, who decides on phases 6 to 8 (about 12 to 18 more agent-days). Nothing starts before
the owner's go (D4).

### Phase 0: `mobile-link` rlib-only, FFI deleted (report item 4, decision D2)

Problem: `crates/mobile-link` has `crate-type = ["rlib", "staticlib", "cdylib"]`. After `ntest`, a
no-op `nbuild` rebuilt it (`Dirty monocode-mobile-link: info of dependency quinn changed`) and
with it `monocode-core` and `monocode-gpui`, 10-35 s per switch.

- Delete `crates/mobile-link/src/ffi.rs` (the C entry points `monocode_link_call`/
  `monocode_link_free`, the Android JNI entry and its test) and `mod ffi;` in `lib.rs`.
- `crates/mobile-link/Cargo.toml` drops `[lib] crate-type` (rlib only) and the
  `[target.'cfg(target_os = "android")'.dependencies] jni` entry. No wrapper crate.
- Items only `ffi.rs` used (for example parts of `Watch`, `exchange`, `watch`, the transcript
  handle) may become dead code; remove what clippy reports as unused, keep what `monocode-core`
  uses. Remove any doc line that mentions the FFI (for example in `CONTRIBUTING.md`) if present.
- First confirm the cause: run `CARGO_LOG=cargo::core::compiler::fingerprint=info` on the
  no-op `nbuild` after `ntest`, before and after the change. If the dirty reason stays, the cause
  is feature unification of `quinn`/`tokio` between the test and build graphs, not the crate
  types, and the fix is to find which dependency enables the differing features in one graph and
  enable the same features where the other graph declares `quinn`/`tokio`. Report that in the PR
  either way.
- Verify: no-op `nbuild` after `ntest` takes under 2 s; `cargo test -p monocode-mobile-link`
  and the `monocode-core` tests that use it pass; root `Cargo.lock` updated (`jni` gone).

### Phase 1: `lib.rs`, thin `main.rs`, layer checker

PR 1a, structural (report items 8 and 3):

- `src/main.rs` becomes `src/lib.rs`: every `mod`, `quit`, `restart`, `data_dir`, the `Quit`
  action and the body of `main` as `pub fn run()`. The new `src/main.rs` keeps the
  `#[global_allocator]` (macOS mimalloc) and calls `monocode_gpui::run()`. `native_tests` moves
  with the code to `lib.rs`.
- `[[bin]] name = "monocode-gpui", path = "src/main.rs", test = false` so `cargo test` builds the
  lib test binary only, and `[lib] doctest = false`, otherwise `cargo test` starts running rustdoc
  over 509k lines.
- `tests/fixtures/` stays: `editor_analysis.rs:543` and `scripts/native-editor/build.mjs:38` read
  `tests/fixtures/large-app.tsx`. It moves with `editor_analysis` in phase 3 (both readers updated).
- An action-registration guard (see Risks): the bin gets a hidden `--list-actions` flag that
  prints `cx.all_action_names()` and exits, and a CI step runs the **built binary** and compares
  the output with a checked-in list. A unit test cannot do this: the lib test binary compiles the
  crate itself instead of linking it as an rlib, so it never sees the linker dropping objects.
- `tests/review_wheel_tmp.rs` (it only uses gpui) becomes a unit test in `vendor/gpui-pre` or is
  deleted if it was a temporary probe (its name says so; ask in the PR). With no integration test
  and `test = false`, `cargo test` no longer builds the plain crate a second time.
- Expected gain: `ntest --no-run` loses the parallel plain-bin compile (14-17 s of CPU per edit,
  121 s cold). The often-quoted 10-30% for item 8 is **not** expected from the lib split itself:
  `clippy --all-targets` checks lib and lib-test, the same two passes as bin and bin-test today.
  The value of 1a is that the bin becomes the thin top of the final layout from the start.

PR 1b, the layer checker:

- `scripts/check-gpui-layers.mjs` plus its `node --test` file, run in `native:test:dev` (so it runs
  on Linux and Windows CI). It reads a layer map (top-level module -> target crate, the table
  above) from `crates/monocode-gpui/layers.json`, scans production code as described in "What the
  module graph looks like" and fails on any reference from a lower layer to a higher one that is
  **not in the baseline** list in the same file.
- It scans `crate::<module>` and `crate::<root item>` (B0). It runs twice: over production code
  and over all code including tests, each with its own baseline, because tests add back-edges of
  their own (for example `file_editor -> settings` has 9 production references and 25 in total,
  `image_lightbox -> settings` exists only in tests).
- The production baseline starts with today's 170 references (51 pairs). Cut PRs remove entries; the
  checker fails if a baseline entry no longer occurs ("stale entry, remove it"), so the list only
  shrinks. A feature PR that adds a new back-edge fails CI with a message naming the fix rule.
- New modules must be added to the map; an unmapped module fails the check.

### Phase 2: cut the base and widgets back-edges (B1 to B5)

Three or four small PRs inside today's crate, each landing on its own:

- 2a: B1, the `prefs` module (preferences, palettes, `ModelChoice`, `Section`, buttons,
  `DockPrefs`) with re-exports from `settings`, and B0 (`paths`, `app_control`); low-layer
  callers switch to `crate::prefs::*`. Upper-layer callers keep the old paths (re-export). No
  production caller below Settings opens it at a section after the move, so the
  `OpenSettings(Section)` action is deferred until one needs it.
- 2b: B2 to B5 except `file_editor -> transcript` (`theme` constants, blame model, `chrome` module
  with `icon_action`, `tabular`, `spinner`, `patch_perf`, `TextSelection`, `file_location`,
  `PreviewPath`).
- 2c: B6's `DismissMenu` and `live_elapsed`, B7, the `MarkdownPreview` global, and the test-only
  edges `fixtures -> transcript` and `image_lightbox -> settings`.
- 2d (if needed): anything the checker still lists for base and widgets.

Done when **both** checker baselines (production and with tests) have no entry whose source is in
`zptah-base` or `zptah-widgets`. Test-only back-edges are fixed by moving the helper down behind
`test-support` or by moving the test up (see "How tests move").
No build-time change is expected from phase 2 (it is the same crate).

### Phase 3: move `zptah-base`

One move PR:

- `git mv` the base modules to `crates/zptah-base/src/`, add `crates/zptah-base/Cargo.toml` with
  only the dependencies they use (gpui, core, `image`, `syntect`, `pulldown-cmark` if needed, the
  macOS crates `traffic_lights` needs), add it to the workspace members and the profile overrides.
- `crates/zptah-base/src/lib.rs` declares the modules `pub mod`. Inside the moved files nothing
  changes except `pub(crate)` -> `pub` where the compiler asks and asset paths.
- Today's crate adds `zptah-base` as a dependency and **re-exports every moved module at its
  root** (`pub(crate) use zptah_base::{theme, popover, input, ...};`), so the 370k lines that
  stay keep writing `crate::theme::...` and need no edit. This is the key to mergeability: open
  feature PRs that only touch the modules that stay rebase with zero conflicts.
- The CI and npm `-p` lists switch to `--workspace` (see "Command lists").
- Verify: the number of tests reported by `cargo nextest list --workspace` equals the number
  before the move (state both numbers in the PR); clippy `-D warnings` on the workspace; the
  layer checker; the measurement in "How to measure".

### Phase 4: move `zptah-widgets`; phase 5: move `zptah-contributors`

Same recipe as phase 3. Widgets depends on base; contributors on base and widgets (B1 and B3
already removed its only back-edges). After phase 5, today's crate holds conversation, monos,
settings and shell: about 395k lines including tests, from 509k.

### Phase 6: `zptah-conversation`

- Cut PRs: 6a B6 (shell helpers and actions to base; partly done in 2c) and the rest of B7; 6b B8 and
  B9 (status model, avatar, `CHIEF_ID`, the `MonoCards` global); 6c B10 and B11 (cloud settings
  actions, `mobile` stays with the Shell code).
- Test helpers: `NoClis` moves to `monocode-core` behind its existing `test-support` feature (it
  only uses `provider::Kind`), as `monocode_core::test_support::NoClis`; its 9 files (33
  `NoClis::new()` calls) change one path. Other helpers that conversation tests take from monos or shell become `test-support`
  items of the lowest crate that can own them, or the test moves up (see "How tests move").
- Move PR 6d: `zptah-conversation`, with the same re-export shim. Done condition as in phase 2,
  both baselines.

### Phase 7: `zptah-monos`, `zptah-settings`, `zptah-shell`

The hardest phase, because `monos` and `shell` are coupled both ways and about 21k lines of monos,
workflows and settings tests build a full `Shell`.

- 7a cut B12: plain types to `zptah-conversation`/base; `ShellAccess` trait in monos for the
  remaining live calls, implemented by the shell.
- 7b test move: tests whose fixture is a `Shell` move to `zptah-shell` under
  `src/integration_tests/monos/...` (same file names), keeping their content; private monos
  internals they touch are exposed through `zptah-monos`'s `test-support` feature. Tests that
  only need a `Monos` entity stay in `zptah-monos`. It lands inside today's crate before 7c and
  makes 7c smaller. It is **not** a pure move: `monos/tests.rs` and its siblings use private
  monos internals through `use super::*`, so the same PR widens those items to `pub(crate)` (and to
  `test-support` `pub` in 7c). Budget for that visibility diff; keep it out of the moved files.
- 7c move PR: `zptah-monos` (monos, agent_dock, workflows).
- 7d move PR: `zptah-settings` (above monos, B13 allowed for now).
- 7e move PR: what is left in `crates/monocode-gpui/src/lib.rs` becomes `zptah-shell` by moving
  `src/` (except `main.rs`) to `crates/zptah-shell/src/`; `monocode-gpui` keeps only `main.rs`.
  One move in flight at a time, as everywhere.

### Phase 8: settings beside monos

Cut B13: the Monos, Chief and Agent Dock settings pages move to `zptah-monos` and register with a
`SettingsPages` global (page id, title, `Section`, render function) that `zptah-settings`
iterates. Then `zptah-settings` depends on conversation only, and an edit in monos no longer
rebuilds settings and vice versa.

### Phase 9 (optional)

If phase 6 measurements show `zptah-conversation` (114k) as the slow crate in the agent loop:
split `transcript` into `zptah-transcript` (under conversation) and `today`/`inbox`/`notes`/`search`
into `zptah-today` (sibling). Plan it with the checker data of that time.

## How tests move

- **Unit tests move with their module.** `#[cfg(test)] mod tests;` and `*_tests.rs` files travel
  with the code they test. Their `use super::*` keeps working.
- **Helpers** shared across crates: `#[cfg(any(test, feature = "test-support"))]` in the lowest
  crate that can own them. `NoClis` goes to core (phase 6). A `#[cfg(test)]` helper that a higher
  layer's tests call (the `image_lightbox` keybinding scenario fn, `FileEditor::markdown_preview`
  and the other `FileEditor` `cfg(test)` accessors) must become
  `#[cfg(any(test, feature = "test-support"))]` when its crate moves (phase 4). Each crate's
  dev-dependencies enable `test-support` of the crates below, plus `gpui/test-support` and `monocode-core/test-support`.
- **Tests that need a higher fixture move up**, never the other way: a test that builds a `Shell`
  lives in `zptah-shell` even if it checks Monos behavior. Most such tests are in phase 7b.
- **Same tests, same count.** Every move PR lists `cargo nextest list --workspace` counts before
  and after; they must match (or the PR explains each difference). No assertion is weakened to
  make a moved test compile.
- **Linux portability** rules stay (`secondary-` keystrokes, macOS-only tests gated with
  `cfg_attr(..., ignore = ...)`). The nextest profile `ci` in `crates/monocode-gpui/.config/nextest.toml`
  applies to the whole workspace, so per-test processes stay.
- **CI shape.** One nextest archive for all gpui-side crates (`--workspace --exclude
  monocode-core`) keeps the 3 shards. Test binaries go from 1 to up to 7; each links gpui, so the
  archive grows. If the archive upload or the link time hurts, shard by crate instead.

## Keeping `main` green and other work mergeable

- **Small, separate PRs.** Cut PRs are a few hundred lines and land between feature PRs like any
  refactor. Move PRs are large in file count but mechanical.
- **Re-export shims** (phase 3 onward) keep `crate::<module>::...` paths valid in the code that has
  not moved, so a feature PR only conflicts with a move PR if it edits a moved file.
- **Rename-aware merges.** A move PR only renames files and changes `pub(crate)` to `pub`, so git
  (merge-ort) detects the renames and replays a feature branch's edits onto the new paths. Keep
  each moved file above 90% similarity: no reformatting, no import reordering in move PRs
  (`cargo fmt` may only touch `lib.rs` and the shims). Verify before merging a move PR by rebasing
  one real open feature branch that touches the moved modules onto it (on 2026-12-05 no such
  native PR is open; #193 already merged).
- **Announce move PRs.** Land them at a quiet time, tell running agents to rebase after. One
  move PR in flight at a time.
- **The checker** blocks new back-edges from the first cut PR on, so feature work cannot undo
  phases that already landed.
- **No behavior change.** Cut PRs move code and turn direct calls into actions or a trait, they do
  not change what the user sees. Each cut PR still runs the related tests; a UI-visible path
  (Settings opening at a section, Mono cards in the transcript) gets its test before the cut.

## Expected build-time gain (estimates)

Model: after a one-line body edit in crate X, cargo reruns rustc for X (incremental) and for
every crate that depends on X (incremental too; when X's public interface did not change, rustc
mostly verifies its dep graph and reuses the rest). The cost scales roughly with the size of X
plus a smaller per-dependent cost. Numbers below are estimates from today's measurements, not
measurements.

| After phase | Edit in | `ntest --no-run -p <crate>` | `nbuild --bin` | `nclippy -p <crate> --all-targets` |
|---|---|---|---|---|
| Today | anywhere | 27-45 s | 10-24 s | 19 s |
| 0 | anywhere | 27-33 s (no core rebuild) | 10-13 s | 19 s |
| 1 | anywhere | 26-33 s (no plain bin) | 10-13 s | 19 s |
| 3-5 | base | 20-35 s (all crates above recheck) | 12-18 s | 5-8 s for base alone |
| 3-5 | conversation, monos, settings, shell | 20-26 s (crate of 395k) | 8-11 s | 14-16 s |
| 6 | conversation | 8-12 s | 7-10 s | 6-9 s |
| 7-8 | shell | 8-12 s | 5-8 s | 6-9 s |
| 7-8 | monos | 9-14 s | 6-9 s | 6-10 s |
| 7-8 | contributors | 3-5 s | 4-6 s | 2-4 s |

Cold builds: the gpui part of the cold test build today is one rustc of 186 s on the critical
path. Split into a chain of 3-4 crates with siblings, pipelined on `rmeta`, the critical path is
estimated at 100-130 s (cold `ntest` 238 s -> about 160-190 s); the cold `nbuild` tail of 51 s ->
about 35-45 s. CI's GPUI test build (4.7 min) should shrink by a similar ratio, but more test
binaries to link may eat part of it.

Weighted by edit frequency (shell 406, conversation 341, monos 208 of 696 commits), the typical
agent edit after phase 8 costs about 8-14 s for test build instead of 27-45 s, and the full
clippy + test + build loop about 20-30 s instead of 70-90 s. Edits in base (about 20% of commits)
cost about as much as today or slightly more, because every crate above re-verifies.

## How to measure

Measure at the end of phases 0, 1, 3, 5, 6 and 8, and put the numbers in that phase's PR body.

- **Setup.** A fresh worktree of the PR's merge commit, target seeded with `cp -c -R` from
  `release-main`, then one warm-up run of each command. Machine quiet (load average under 2, no
  other cargo or Native Dev). Same `-p` set within a series.
- **Edit sample.** One leaf file per crate, a one-line string change that does not change any
  signature: base `beta_badge.rs` (the file used in the 2026-12-05 baseline), widgets
  `diff_view.rs`, contributors a leaf under `contributors/`, conversation `context_meter`-like
  leaf under `conversation/`, monos `monos/avatar.rs` (after phase 6 its replacement leaf), shell
  `shell/github_star.rs`. Also one **signature** change in base (a new `pub fn`) to measure the
  worst case.
- **Commands per edit**, each 3 times, report the median and the range:
  `cargo ncheck -p <crate>`, `cargo nclippy -p <crate> --all-targets -- -D warnings`,
  `cargo ntest -p <crate> --no-run`, `cargo nbuild --bin monocode-gpui`, with `--timings` kept
  for the record.
- **Cold**: `cargo nbuild --bin monocode-gpui`, `cargo nclippy --workspace --all-targets`,
  `cargo ntest --workspace --no-run` on an empty target (crates.io artifacts seeded).
- **No-op switch**: `ntest --no-run` then `nbuild --bin` with no edit; must be under 2 s from
  phase 0 on.
- **CI**: wall time of `native.yml` and of its `GPUI test build` job over the first 5 runs after
  the phase, against the 6 baseline runs (11-17 min, GPUI test build 4.7 min).
- **Disk**: size of `target/native-dev/incremental` after 10 edits (baseline 8 -> 23 GB).

The measurement harness of the 2026-12-05 report (a shell script with `/usr/bin/time -l` and
`--timings`) is reused from the scratch dir; it is not committed.

## Risks

| Risk | Effect | Mitigation |
|---|---|---|
| A move PR conflicts with every open feature PR | Lost work, rebase pain | Re-export shims, pure-rename moves, one move in flight, announced, rebase of a real open branch tested before merge |
| Hidden cycle the textual scan missed (glob re-exports, `super::super::`) | Move PR does not compile | The compiler finds them in the move PR; fix with a cut PR first, never inside the move |
| Edits in base get slower (every crate above re-verifies) | Worse loop for theme and input work | Keep base small and stable; measure; split base into `zptah-theme` and `zptah-base` if needed |
| GPUI actions registered through `inventory` are dropped if the linker drops an unreferenced object | Keybindings or keymap entries silently stop working. Starts in phase 1, when the code becomes an rlib | The `--list-actions` guard of phase 1: CI runs the built binary and compares with a checked-in list, after every move |
| `pub(crate)` -> `pub` widens APIs | Harder to see what is internal; rustc does not warn on unused `pub` items of a library | Only items the compiler asks for; turn on `unreachable_pub` per crate later if it stays noisy-free, and review `pub` additions in move PRs |
| Moved code loses build-script data or source-scan coverage | Wrong version in the updater; branding or source checks pass by looking away | `build.rs` per consuming crate, scans widened to every crate (see "Build and test setup") |
| More test binaries | Larger nextest archive, more link time on CI | One archive, measure; shard by crate if it grows too much |
| New crate without the `native-dev` override | Panic backtraces lose file and line (`debug = 0`) | Checklist item in every move PR; the layer script checks every member has the override |
| Feature unification differs per `-p` set | Cross rebuilds like today's mobile-link one | Same `-p` set per task (CLAUDE.md), `--workspace` in CI |
| Cut PRs change behavior by accident (actions instead of calls) | Settings opens on the wrong section, cards missing | A test for each converted path before the cut lands |
| Asset paths break after a move | Missing icons at runtime, not at compile time for `env!` paths | `include_bytes!` fails at compile time; the `env!` image paths get a test that the file exists |
| Effort overruns in phase 7 | Long-lived split branch | 7b (test move) lands alone first; phases 0-6 already give most of the gain and can be the stopping point |

## Open questions

Q1 (names), Q2 (FFI), Q3 (scope), Q5 (upstream rules) are answered by D1, D2, D3 and D5.
Still open, with the default used if there is no answer:

| # | Question | Default if no answer |
|---|---|---|
| Q4 | May move PRs land at announced times when other agents must rebase, and should long-running native branches land before phase 3? | Yes, land long branches first |
| Q6 | Is `tests/review_wheel_tmp.rs` a probe that can be deleted, or a test to keep (moved to `vendor/gpui-pre`)? | Move it to `vendor/gpui-pre` |
