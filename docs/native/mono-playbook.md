# Mono playbook and nightly check

P2 of [`docs/design/long-context-memory.md`](../design/long-context-memory.md). Code:
`crates/monocode-core/src/mono/playbook.rs`, the desktop page `crates/zptah-monos/src/monos/playbook_ui.rs`.

## Playbook

The playbook is the process a Mono owns, in the user's words. For example "watch zptah PRs": what to watch, the steps,
what done means, where to look and when to ask the user. It is `PLAYBOOK.md` in the Mono's folder in the app data
(never in a repo), next to `SOUL.md`.

- **The user writes it.** Desktop: Mono settings > Playbook, an editor that saves when it loses focus (the same editor
  as Soul). PWA: Mono profile > Mind > Playbook, read only, like Soul and Memory (`mono.file` with `file: "playbook"`).
  `mono.saveFile` stays denied for web devices.
- **The Mono reads it.** It comes back in every turn as a `<playbook>` block of the Mono's context (at most 12 KB; the
  rest is read with `playbook.read`), habit runs included.
- **The Mono cannot write it.** There is no app action that writes it, and the block tells the Mono to propose
  changes as a diff in its reply instead.

## Nightly check

An opt-in habit with the fixed id `nightly-check`, **off by default**. The switch is on the Playbook page. Turning it on
adds the habit (daily at 02:00; the user can move it in Habits), and turning it off removes it. The PWA profile shows
whether it is on.

Each run:

- reviews the board (items waiting for the user, overdue checks, stalled items);
- checks the PRs on the board or in the playbook (CI, reviews, conflicts, merged or closed while still open);
- looks at sessions (failed, goal not met, waiting for an answer);
- looks at costs: `usage.recent` (the tokens the providers reported for the Mono's chat and the sessions it started)
  and `cloud.list` (workspaces still running with no active session);
- compares all of this with the playbook (skipped steps, references that no longer exist).

It writes one short report with only what needs the user. A quiet run replies `NOTHING_TO_REPORT`, so nothing reaches
the chat.

**It changes nothing.** A run of the `nightly-check` habit is held at Observe at the app's gate, whatever the Mono's
autonomy, and it may not write its own notes either (soul, memory, board): it reads untrusted PR and session text,
so only reads go through and everything else is refused and logged, an owner-approved Chief proposal included. This holds even if its instructions are edited.

**Its own tools are read only too.** The gate holds the app's actions; the provider's shell and file tools are a separate path, so the run also starts with `AccessMode::ReadOnly` (`playbook::run_access`), while every other habit run keeps full access. ReadOnly does not lower the Mono's browser level, so the run also starts without the Mono's browser (`playbook::run_mono`, which also sets its autonomy to Observe so its rules name the level the gate holds it at); other habit runs keep both.

**Only the app's MCP server.** The user's own MCP servers sit outside every app gate (a GitHub server could merge or comment), and at ReadOnly Codex never asks before an MCP call. So the run is launched with `Settings::isolate_mcp` (`playbook::run_isolates_mcp`, set in `start_run` in `scheduler.rs`), and the launch (`provider::configure_cli`) keeps only the app server: Claude gets `--strict-mcp-config` with a config holding only that server, no visual server, `--setting-sources=` (no user, project or local settings, so none of the user's `permissions.allow` rules can let a tool run without reaching the app's `can_use_tool`, which denies it at ReadOnly) and hooks off. Codex gets `features.apps=false`, `features.plugins=false` and `mcp_servers.<name>.enabled=false` for every server named in the Codex home's, `/etc/codex`'s or a project's `config.toml` (Codex merges `-c` tables, so `mcp_servers={}` would not clear them); a server name Codex cannot take as a key stops the run instead. A warm process started without the isolation is never reused for it (`parked::key`). Only the Claude and Codex launches implement this isolation: Pi, OpenCode and the ACP agents load MCP servers from their own configuration, so `run_operation` refuses an isolated launch on any other harness (`provider::isolation_refusal`) and the nightly check reports that it runs only on Claude or Codex. With a non-default Codex home the run still reads `$HOME/.codex/config.toml` as a project layer; if Codex does not load it, an override for one of its servers stops the run rather than leave a server on. `/etc/codex/config.toml` is read only on Unix. Because user settings are skipped, a Claude account that authenticates through an `apiKeyHelper` in its settings cannot run the nightly check.

It cannot edit `PLAYBOOK.md`, `SOUL.md` or `MEMORY.md` on disk, merge, push or delete. It can still **read**: the run starts in `$HOME` with Read, Glob and Grep, so it can read files the user can read there (for example `~/.aws` or a project's `.env`). It also reads untrusted text (PR titles and bodies, session output), so a prompt injection there could make it quote such a file in its report, which reaches the Mono's chat and, through a push, the paired phone. Secrets in the report are masked by pattern like other card and log text, which catches common token formats but not every secret. A check that needs a command that writes, or a login, is not possible there: the instructions tell it to report "could not check" instead of guessing. The nightly check runs only on Claude or Codex, where this is verified: on Pi, OpenCode or an ACP agent (Cursor, Devin, Gemini, ...) the run is refused before anything launches (`provider::isolation_refusal`), so ReadOnly never has to rely on such an agent asking before it acts.

## `usage.recent`

`usage.recent {hours?}` (1 to 168, default 24) is a read. It sums the `turnMetrics` the providers reported on each
transcript turn that started in the window, for the Mono's chat and every session it started:
`{hours, sessions: [{sessionId, title, role, turns, inputTokens, outputTokens, cacheReadTokens, cacheWriteTokens}],
total, note}`, heaviest first. Habit runs and turns without a report are not counted. There are no money amounts,
because prices depend on the account.
