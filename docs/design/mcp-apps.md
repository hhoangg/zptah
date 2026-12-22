# zptah as a local MCP server for outside hosts

Status: proposal, for discussion. Docs only; no code in this PR. Code references are to `main`.

This doc replaces an earlier draft that also made zptah an MCP Apps host and a remote server. The maintainer's review dropped both; the reasons are kept in "Decided against" so they are not rediscovered.

**Proposal (S1):** zptah offers a few read tools and one handoff tool to MCP hosts running on the same Mac (Claude Desktop, VS Code, Cursor), over stdio, reusing the existing `monocode_app` bridge. Nothing is exposed remotely. MCP Apps UIs (`ui://` resources) are an optional later step on the same server.

## How MCP is wired today

- **The provider CLI owns the user's servers.** Claude loads them from its own config (`~/.claude.json`, project `.mcp.json`, plugins) and Codex from its TOML. zptah only reads and edits those files (`monocode-core/src/mcp.rs`, `mcp/project.rs`, `mcp/account.rs`). It is not an MCP client for them. Servers, OAuth tokens and `.mcp.json` approval are per Claude account (ADR 0016).
- **zptah adds up to three servers of its own to a session.** For Claude they are written to a private 0600 file passed as `--mcp-config` (`provider.rs`, `write_mcp_config` and the launch code around line 2449-2513):
  - `monocode_app` (`mono/bridge.rs`, `MCP_SERVER`). A stdio child, `monocode-gpui app-mcp`, with one tool, `app {action, input, requestId}`. Only a Mono session gets it (`mcp_server` returns `None` without a `MonoContext` and the three env keys). The Chief gets a restricted action set through `--chief`.
  - `zptah_browser` (`mono/browser.rs`), when the browser is attached.
  - `monocode_visual` (`visual_bridge.rs`), for a live turn.
- **The bridge's capability is per session.** `MONOCODE_APP_ENDPOINT` is a loopback TCP listener on `127.0.0.1:0` (an ephemeral port). `MONOCODE_APP_TOKEN` is `sha256(secret:session)` (`bridge.rs`, `token()`), so it proves "this Mono session" and nothing else. The app then checks every call against that Mono's projects and `mono/autonomy.rs` (`ACTIONS`).
- **Payments are gated only in the browser** (`mono/autonomy.rs`, `PAYMENTS_ASK`: "In the browser a payment ... always asks"; #316 removed the autonomy levels). There is no payment marker on `agent::Approval` and no check on arbitrary MCP tool calls.
- **Visuals.** Desktop draws them natively in GPUI (`docs/native/visuals.md`). The PWA already renders the visual tree with working controls through `visual.dispatch` (`web/docs/features.md`, F-73).

## S1: the local server

### Shape

- A new mode of the existing bridge, `monocode-gpui app-mcp --host <client>`, next to `--chief` (`bridge.rs`, `CHIEF_FLAG`). The shim speaks the same stdio JSON-RPC and talks to the same loopback listener.
- It does **not** serve the generic `app` tool. It serves a fixed list of typed tools, so a host's model never sees `vault.*`, `terminals.*` or `sessions.start`.
- Setup is explicit. Settings gets "Allow local MCP hosts" (off by default). Turning it on lets the user add a client by name, which creates a host token and shows the config snippet to paste into the host. Removing the client revokes the token.

### A new token type

The session token above cannot be reused: it names a Mono session, and an outside host is not one.

- A **host token** is random per client, 32 bytes, stored sealed with the other app secrets (like the vault: `mono/vault.rs`) and shown once. It is separate from `sha256(secret:session)`.
- The listener checks the token kind first. A host token reaches only the host allowlist, whatever `action` is sent. The allowlist lives in the app next to `ACTIONS`, not in the shim, because the shim runs in the host's trust domain.
- The endpoint port changes on each app start. The app writes the current endpoint to a 0600 file in its data dir while hosts are allowed, and the shim reads it (the token stays out of that file). Settling this is part of S1's first PR.
- Same rules as the existing bridge: loopback only, constant-time token compare, 1 MiB request cap.
- The host token is per client, not per Claude account (ADR 0016). S1 never reads or writes provider accounts, their tokens or `accounts.list`.

### Tools

| Tool | Maps to | Notes |
|---|---|---|
| `sessions_list` | `sessions.list` | Title, project, status, last activity. Scoped to the projects the user chose for that client. |
| `board_list` | `board.list` | The Mono task board, read only. |
| `board_handoff` | `board.add` | Creates a task for one Mono the user picked for that client. See below. |

`sessions.read` (transcript text) is not offered at first: it would send conversation text to a third-party model.

The allowlist is an allowlist. These are never reachable with a host token, and a test must prove each one refuses:

- `vault.*` and every vault or credential card or prompt.
- `sessions.answer` in any form (`approve`, `always: true`, `skip`, `choice`, `text`) and any decision on a provider approval. Provider approvals and questions (`agent::Approval`, `agent::Question`) stay on the desktop and phone.
- `sessions.start`, `sessions.send`, `sessions.stop`, `sessions.delete`, `terminals.*`, `cloud.*`, `memory.*`, `habits.*`, `workflows.*`, `today.*`, `monos.send`, `app.update`, `accounts.list`.

Because approvals are not offered, the payment problem does not arise in S1. It needs no payment detection and no `payments-ask` marker. If approvals are ever added, that is a new design: payment detection in an arbitrary provider approval cannot rely on server hints, and the safe default is "needs you on desktop" for everything.

### Handoff and prompt injection

The external host's model is an untrusted caller. A prompt-injected host can call `board_handoff` with hostile text.

- `By` (`mono/board.rs:112`) has `Mono`, `Habit` and `User`. S1 adds an `External` value carrying the client name, so the board and the UI can tell the origin.
- The task lands in the one Mono the user chose for that client. It is shown in the app as "from <client>". The Mono receives its text fenced as untrusted data, as it already does for text from sessions and other Monos, and does not start it until the user accepts it. The first task from a client always needs that acceptance; later ones follow a setting that defaults to "ask every time".
- Limits: title 200 characters, body 4 KB, 10 handoffs per hour per client, all logged in the action log with the client name.
- Every tool takes a project only from the client's scope, never from input.

### What leaves the Mac

Session titles and board task titles reach the host's cloud model. So the defaults are: read tools only until the user turns handoff on, chosen projects only, and an option to hide project names. Vault values, payments, terminals, file contents, transcripts, memory, tokens and keys are never returned.

## Later: MCP Apps UIs on the same server

Optional, only if S1 is used. The server may declare `_meta.ui.resourceUri` on `sessions_list` and `board_list` and serve a `ui://` HTML resource, for hosts that advertise the `io.modelcontextprotocol/ui` extension. The tools keep a text result, so hosts without UIs work unchanged.

- Each UI is one static HTML file with no network (`connectDomains` empty). Its data arrives as `tool-result`.
- zptah renders nothing itself: the host owns the sandbox.
- Spec version checked: 2026-01-26 (SEP-1865) and the `@modelcontextprotocol/ext-apps` package. On npm today the `latest` tag is 2.2.0 and the `release-2.0` tag is 2.0.3. The earlier draft's claim that the wire format is unchanged from 1.x was not verified, so it is dropped. Pin the version when this step starts.

## Decided against

| Idea | Why not |
|---|---|
| **zptah as an MCP Apps host** (webview in chat, MCP client of its own) | Low value for high cost. It needs a second MCP client that resolves the same server set the provider loaded (scopes, project `.mcp.json`, plugins, per-account approval, ADR 0016). A second stdio instance would run a command taken from a repo, which must honour the provider's project-server approval (`mcp/project.rs`, `Approval`) or a cloned repo makes zptah run an unapproved server. OAuth tokens belong to the provider CLI per account, so zptah would need its own flow and sealed storage for each. The webview itself does not fit GPUI (no native child-view slot) and on Linux needs GTK-based wry next to GPUI's own X11/Wayland windows, with child-webview embedding likely working on X11 only. |
| **A PWA sandbox on `apps-sandbox.zptah.app`** | Conflicts with the domain rule: nothing else may be hosted on `zptah.app` or its subdomains (`web/docs/architecture.md`, "Domain rule"). It would also change the T1 model in `web/docs/security.md` ("No raw HTML anywhere; strict CSP; Trusted Types"), and a same-site subdomain allows cookie tossing. The PWA already renders visuals natively (F-73). |
| **S2: remote server through the relay (OAuth for Claude web and ChatGPT)** | Gives a third-party cloud everything it is handed, needs its own OAuth server and tokens, and cannot offer approvals safely (see above). |
| **`approvals.decide` and `questions.answer` for outside hosts** | A host cannot be told apart from its prompt-injected model, so it could approve a pending Bash command. Out of S1. |
| **Converging zptah's cards on the MCP Apps format** | Only useful for a host, which is dropped. |

## Phased PRs

1. **S1a: host token and allowlist.** The token type and storage, the listener check, the `--host` shim, and the Settings page. Tests (Linux-portable): a host token refuses every action not in the allowlist, including each item in the never-list; a session token cannot use host tools; project scoping holds; a removed client is refused.
2. **S1b: `board_handoff`.** The `By::External` value, fencing, the acceptance step, limits and logging. Tests: limits, fencing, the first-task acceptance.
3. **S1c (optional): `ui://` resources** for the two read tools.

## Risks

- **A host token is a new credential.** It is sealed, shown once, per client and revocable; a leaked token grants the allowlist only, scoped to the client's projects.
- **Prompt injection through handoff.** Mitigated by fencing, acceptance, limits and the origin label.
- **Allowlist drift.** `ACTIONS` already has a test that fails for an unclassified action; the host allowlist gets the same test, so a new action is host-denied until someone adds it deliberately.
- **Spec drift** only matters for S1c.

## Open questions for the maintainer

1. Is S1 with read tools plus handoff the right size, or read tools only first?
2. Should the handoff target be one Mono chosen per client, or the user's inbox that any Mono may take?
3. Is S1c worth doing, or does the text result suffice?
