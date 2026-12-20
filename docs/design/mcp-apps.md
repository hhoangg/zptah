# MCP Apps in zptah

Status: proposal, for discussion. Docs only; no code in this PR.

zptah would take part in MCP Apps from both sides:

- **As a host:** render the interactive UIs that MCP servers return, in Mono chats and sessions.
- **As an app/server:** offer zptah's own tools and UIs (session list, approvals, the Mono board, handing a task to a Mono) to external hosts such as Claude, ChatGPT and VS Code.

## Facts found (2026-12-20)

### The spec

These facts come from the stable spec, version 2026-01-26 (SEP-1865, Extensions track), and its SDK.

- **Extension id and negotiation.**
  - The extension id is `io.modelcontextprotocol/ui`.
  - A client declares it under `capabilities.extensions["io.modelcontextprotocol/ui"]` with `mimeTypes: ["text/html;profile=mcp-app"]`.
  - Servers should check that capability before registering UI tools, and should give a text fallback.
- **UI resources.**
  - They use the reserved `ui://` scheme and the mimeType `text/html;profile=mcp-app`.
  - They are fetched with `resources/read` and are complete HTML5 documents.
  - A tool links to its UI through `_meta.ui.resourceUri`.
  - `_meta.ui.visibility` lists `"model"` and/or `"app"`. Hosts must hide app-only tools from the model, and must reject calls from the view to tools that are not marked `"app"`.
- **Sandbox.**
  - Web hosts use a double iframe: an outer sandbox proxy on a different origin with `sandbox="allow-scripts allow-same-origin"`, and an inner view loaded with a CSP built from the resource metadata.
  - The handshake is `ui/notifications/sandbox-proxy-ready` followed by `sandbox-resource-ready`.
- **Transport.** JSON-RPC 2.0 over `postMessage`.
  - View to host:
    - `ui/initialize` and `ui/notifications/initialized`
    - `tools/call`, `resources/read` and `notifications/message`
    - `ui/message`, `ui/open-link` and `ui/update-model-context`
    - `ui/request-display-mode` (inline, fullscreen or pip)
    - `ui/notifications/size-changed`
  - Host to view:
    - `ui/notifications/tool-input`, `tool-input-partial`, `tool-result`, `tool-cancelled` and `host-context-changed`
    - `ui/resource-teardown`
- **CSP and permissions.**
  - `_meta.ui.csp` declares `connectDomains`, `resourceDomains`, `frameDomains` and `baseUriDomains`. The defaults are restrictive (`connect-src 'none'`), and hosts must never allow domains that weren't declared.
  - `_meta.ui.permissions` lists `camera`, `microphone`, `geolocation` and `clipboardWrite`. Hosts *may* grant them.
  - `_meta.ui.domain` asks for a dedicated sandbox origin.
- **Security guidance in the spec.**
  - Always render in a sandbox.
  - Validate and log every message from the view.
  - Enforce the declared CSP.
  - Mark the sandbox boundary clearly in the UI.
  - Limit CPU and memory.
  - Consider hashing or signing UI resources.
- **SDK.** `@modelcontextprotocol/ext-apps` 2.0.0 has four parts: `App` (for views), `/react`, `/app-bridge` (for hosts) and `/server`. The wire format is unchanged from 1.x.
- **Hosts.** At launch these were Claude (web and desktop), Goose and VS Code. ChatGPT followed, as OpenAI's Apps SDK was folded into the standard. Later lists add GitHub Copilot, Cursor, Postman and MCPJam. The lists disagree; the client matrix is authoritative.
- **Still open.** The `ui/initialize` example params in the spec don't match its own interface, so the SDK types win. A newer draft exists and was not reviewed.

Sources:

- Spec: <https://github.com/modelcontextprotocol/ext-apps/blob/main/specification/2026-01-26/apps.mdx>
- Overview: <https://modelcontextprotocol.io/extensions/apps/overview.md>
- Client matrix: <https://modelcontextprotocol.io/extensions/client-matrix.md>
- Launch post: <https://blog.modelcontextprotocol.io/posts/2026-01-26-mcp-apps/>
- SDK README: <https://cdn.jsdelivr.net/npm/@modelcontextprotocol/ext-apps@2.0.0/README.md>
- Agentic AI Foundation post: <https://aaif.io/blog/mcp-apps-extending-the-frontier>

### The code today

- **No MCP client.** zptah doesn't connect to MCP servers itself. It passes their configuration to the providers: a private 0600 `--mcp-config` for Claude (`monocode-core/src/provider.rs:1695`), and `mcpToolCall` events and elicitation for Codex (`provider.rs:940,1457`). The user's servers are managed in `monocode-core/src/mcp.rs` and `zptah-settings/src/settings/pages/mcp.rs`.
- **One MCP server, per turn.** `monocode-core/src/visual_bridge.rs` publishes `monocode_visual` only for the length of a live turn.
- **No webview.**
  - No crate depends on `wry` or any other webview.
  - Visuals are drawn natively by GPUI (`docs/native/visuals.md`), and the phone shows only their title.
  - The browser feature drives the external Ardia browser through a CLI (`docs/browser/zptah-browser.md`).
- **Cards.**
  - `chat.card` covers `pr`, `session`, `choices` and `habit` (`mono/cards.rs`).
  - `agent::Approval` and `agent::Question` are defined in `agent.rs:310,344`.
  - GPUI renders them in `zptah-monos/src/monos/cards.rs` and `zptah-conversation/src/transcript.rs`; the PWA in `TranscriptTurn.tsx` and `QuestionForm`.
- **Remote access.**
  - The PWA and peers pair with a passkey, a fingerprint check and Noise IK end to end. The relay sees only opaque bytes (`web/docs/security.md`).
  - Devices are `read` or `control`, scoped to chosen projects.
  - Desktop peers are rate-limited and never get file or conversation text (`docs/native/desktop-peers.md`).
- **Vault and payments.**
  - Vault values are sealed with AES-256-GCM, and only the user can reveal them (`mono/vault.rs`).
  - `payments-ask` is the only hard rule (`mono/autonomy.rs`, `docs/native/mono-autonomy.md`).

## Part 1: zptah as an MCP Apps host

### 1.1 Who talks to the server

The provider keeps owning the calls the model makes. zptah adds a small MCP client of its own, in a new `monocode-core/src/mcp_apps/` module, for the same configured servers (the stdio or HTTP entries from `mcp.rs`). It is used for only two things:

1. **Fetching the UI.** When the provider reports a tool call whose tool declares `_meta.ui.resourceUri`, zptah calls `resources/read` for that `ui://` resource itself. It learns tool metadata from its own `tools/list`, cached per server.
2. **Calls the view makes.** `tools/call` and `resources/read` from the view go to the server through zptah's client, never through the model.

In `initialize`, zptah advertises `extensions["io.modelcontextprotocol/ui"]` with `text/html;profile=mcp-app`. The tool input and result come from the provider event stream (the Claude `tool_use`/`tool_result` blocks and Codex `mcpToolCall`) and are forwarded to the view as `tool-input` and `tool-result`.

An open question: Claude Code's `--mcp-config` starts its own instance of each server. zptah's client would start a second instance, so a stateful stdio server would have two copies. Remote HTTP servers don't have this problem. For stdio, phase H1 starts the second instance lazily, only when a UI is shown, and the doc for the settings page warns about it.

### 1.2 Desktop rendering (GPUI)

**Plan A: an embedded webview.** Use `wry` (WKWebView on macOS, WebView2 on Windows, WebKitGTK on Linux) as a child view inside the transcript, at the card's bounds.

- The height follows `ui/notifications/size-changed`, up to a cap of 600 px. Beyond that the view scrolls, or the user can choose "Open full".
- `fullscreen` opens a separate window. `pip` is not supported at first.
- The first release is macOS only. Windows and Linux follow once the embedding is proven there.

**This is the main risk.** GPUI draws everything itself on Metal, Vulkan or DX; it has no native child-view slot or z-ordering with system views, and no shared input focus. A native webview layered over a GPUI element has to follow scrolling, clipping, popovers drawn above it, IME and focus by hand. Phase H0 is a spike that answers exactly this.

**Plan B (fallback): a separate window.**

- The card in the transcript stays native and shows the tool name, the server, a summary of the result, and an "Open app" button.
- The button opens a small borderless window on top that holds only the webview, linked to its card.
- There are no clipping problems, at the cost of a less inline experience.
- If the H0 spike fails on a platform, that platform uses plan B. A platform where neither works gets the text fallback.

**Text fallback.** This is the server's text `content` from the tool result, as it is rendered today, plus a "UI available on desktop" chip. It is used for:

- every platform without a webview,
- every server whose UI fails to load,
- when the user turns UIs off.

**Sandbox on desktop.** A native webview has no parent origin, so zptah adapts the double iframe instead of copying it:

- The webview loads only an internal, read-only proxy page from a custom scheme (`zptah-app://sandbox/`), never from `file:`.
- That page creates the inner `<iframe sandbox="allow-scripts">` with `srcdoc` and the CSP built from `_meta.ui.csp`. The inner frame does not get `allow-same-origin`.
- The webview itself:
  - has no IPC handler except the one `postMessage` bridge;
  - refuses navigation (outside links open only through `ui/open-link`, which needs the user's confirmation);
  - has no file access, devtools off in release builds, and a separate, non-persistent data store for each view.
- `_meta.ui.permissions` are not granted at first. `clipboardWrite` may come later behind a prompt.

### 1.3 PWA

- **Double iframe as in the spec.** The proxy is served from a separate origin, `apps-sandbox.zptah.app`, a static page with a strict CSP and no cookies, never from `zptah.app`.
- **Getting the HTML to the phone.** The desktop fetches the HTML and sends it inside the Noise channel, like any other transcript data. It never goes to R2 or the relay in plain text. Large resources (above 1 MiB) use the existing sealed file transfer.
- **Calls from the view on the PWA** are sent through the desktop. They are allowed only when the device has `control` and the project is shared with it. A `read` device can show the UI, but its tool calls are refused with a clear error.

### 1.4 iOS (later)

WKWebView, with the same proxy page as the PWA, bundled in the app. Not in scope for the first phases.

### 1.5 Which tools a view may call

A view may call only:

- tools on **its own server**,
- whose `_meta.ui.visibility` includes `"app"`,
- after a gate.

The rules:

- **Never zptah's internal tools.** That covers `memory.*`, `chat.*`, the vault, `zptah_browser`, the terminal and sessions.
- **Per-server switch.** Each server gets "Allow app UIs to call tools": Ask first (the default), Always, or Never. "Ask" shows the tool name and arguments once per tool per session.
- **Autonomy applies.** Calls from a view inside a Mono's chat go through the same autonomy gate as the Mono. `payments-ask` is checked against the tool name, arguments and server-declared hints, and is never bypassed. A payment from a UI always asks the owner on the desktop.
- **Rate limit.** 30 calls per minute per view. Every call is written to the session log as "UI called X".
- **Messages back to the chat.**
  - `ui/message` puts the text into the composer for the user to send. It is never sent automatically.
  - `ui/update-model-context` is added as a clearly labelled block, "From app <server>:", and is limited to 4 KB.

### 1.6 Prompt injection and other risks

- **The UI as an injection channel.** `ui/message` and `ui/update-model-context` are text from a third party. They are therefore labelled as untrusted, never auto-sent, and size-limited. A Mono treats them like web content: it does not follow instructions found inside them.
- **Social engineering.** A view could imitate zptah's approval UI. The view's frame always has a zptah-drawn border with the server's name, and zptah's own approvals are never drawn inside a webview.
- **Exfiltration.** CSP `connect-src` follows the declared domains only. The domains are shown the first time a server's UI is used ("This app connects to: …"). Because the inner frame is sandboxed, it can't reach zptah's storage.
- **Resource abuse.** One live webview per visible card. Views that scroll offscreen are suspended after 30 s and torn down after 5 minutes, using `ui/resource-teardown`.
- **Changing HTML.** zptah records the sha256 of every `ui://` resource it shows. When a resource changes, the user is asked again whether the app's UI may call tools.

### 1.7 Settings

The MCP settings page gets a section for each server:

- a "Show app UIs" toggle,
- the tool-call switch from 1.5,
- the declared domains,
- the last resource hash.

An app-wide "Show MCP app UIs" toggle defaults to on, with tool calls set to Ask.

## Part 2: zptah as an MCP App and server for external hosts

### 2.1 Transport and auth

- **Phase S1: local stdio.** A command such as `monocode-gpui mcp` or a small `zptah-mcp` shim, for hosts on the same Mac (Claude Desktop, VS Code, Cursor).
  - It talks to the running app over the existing local control channel (the one the app CLI uses).
  - It is allowed only when the user has turned on "Allow local MCP hosts" in Settings, and each new client name is confirmed once.
- **Phase S2: remote HTTP through the relay (behind a flag).** For Claude web and ChatGPT.
  - Streamable HTTP served by the relay, which forwards requests into the Noise channel to the desktop.
  - The relay never sees plaintext beyond what HTTP to the external host requires. **The external host itself sees everything it is given**, and that limits what S2 may expose.
  - Auth is OAuth 2.1, whose consent screen is a passkey re-authentication at `zptah.app`. That creates a pairing entry like a PWA device, with `read` or `control`, chosen projects, revocation in Settings → Devices, and the same rate limits as desktop peers.

### 2.2 Tools and UIs

| Tool | Visibility | Mode | UI resource |
|---|---|---|---|
| `sessions.list` (project, status, title, last activity) | model, app | read | `ui://zptah/sessions` |
| `board.list` (Mono task board) | model, app | read | `ui://zptah/board` |
| `board.handoff` (create a task for a Mono, with a title, a body and links) | model, app | control | uses `ui://zptah/board` |
| `approvals.pending` | model, app | read | `ui://zptah/approval` |
| `approvals.decide` (approve or deny one non-payment approval) | app only | control | — |
| `questions.answer` | app only | control | `ui://zptah/question` |

Every tool also returns a text `content`, so hosts without UIs still work.

The UIs are built with `@modelcontextprotocol/ext-apps` into one HTML file each, with no `connectDomains`: all their data arrives as `tool-result` or through `tools/call`.

### 2.3 What never leaves the Mac

- **Vault values.** Not even their metadata beyond the entry names, and only if a later phase needs them.
- **Payments.** Approvals marked `payments-ask` are listed as "needs you on desktop". They have no approve button, and `approvals.decide` refuses them on the server side.
- **Everything else that stays local:**
  - terminal input and output, and file contents;
  - transcripts beyond the title and last-message preview (which can be turned off);
  - memory and wiki pages;
  - tokens, keys and the ClickUp/Jira credentials.
- **Desktop-only actions.** Starting a session in an arbitrary folder, or changing settings and autonomy.

### 2.4 Risks

- **The external host's model is an untrusted caller.** Prompt injection in that host could call `board.handoff` with hostile instructions. Mitigations:
  - Handoffs land as board tasks marked `source: external (<client>)`.
  - A Mono treats such a task's body as untrusted input.
  - The first handoff from each client needs the user's confirmation on the desktop.
- **Data leaving.** Session titles and Mono task titles reach a third-party cloud. The defaults are therefore `read` and scoped to the projects the user picks, and project names can be hidden.

## Part 3: converging zptah's cards on the MCP Apps format

GPUI keeps rendering natively, and no HTML is added to the desktop. The MCP Apps format becomes the **interchange format**: each card type gets an internal descriptor shaped like a tool and its UI resource.

| zptah card | `ui://` | tool-input | tool-result |
|---|---|---|---|
| Approval (`agent::Approval`) | `ui://zptah/approval` | tool, args, risk | decision |
| Question (`agent::Question`) | `ui://zptah/question` | questions, options | answers |
| `chat.card` pr / session / choices / habit | `ui://zptah/card/<type>` | card JSON | chosen option |
| Visual | `ui://zptah/visual` | visual spec | — |

What this gives:

1. Part 2 reuses the same JSON for external hosts, with an HTML renderer for each card.
2. The PWA could later render a visual through that HTML renderer instead of showing only its title.
3. One validation path for card JSON.

Native rendering is never replaced.

## Phased PRs

1. **H0: spike, no ship.** wry inside a GPUI element on macOS: following scroll and clipping, focus, IME and teardown. Produces a short doc that decides plan A or plan B for each platform.
2. **H1: core.**
   - `mcp_apps` client: `tools/list` cache, `resources/read`, capability advertisement and resource hashing.
   - Tests use a fake stdio server fixture, so they are Linux-portable.
3. **H2: desktop render.**
   - The MCP App card with the text fallback, the proxy page, the CSP builder, and the `postMessage` bridge limited to the allowed methods.
   - Tests: unit tests for the CSP builder (each domain list maps to the right directive, the defaults), and a test that the bridge rejects disallowed methods and tools that aren't `"app"`.
4. **H3: tool-call gate.**
   - The per-server switch, autonomy and `payments-ask` checks, the rate limit and the log.
   - Tests: allowed and denied matrices.
5. **H4: PWA.** The sandbox origin, the HTML sent over Noise, and the `control` check. Tests are Playwright tests with a fixture app.
6. **S1: local stdio server.** Read tools and their UIs, then `board.handoff` and `approvals.decide`.
   - Tests: payments are refused, and project scoping holds.
7. **C1: card descriptors.** The interchange JSON and its HTML renderers for S1.
8. **S2: remote HTTP and OAuth through the relay**, behind a flag, with its own security review.
9. **H5: Windows and Linux render, then iOS.**

## Migration

- Nothing is stored yet, so there is no data migration.
- New settings keys are added with defaults: UIs on, tool calls Ask, local MCP hosts off, remote off.
- The resource hash and per-server choices go into a new `mcp_app_trust` table.

## Risks

- **GPUI and webview embedding** (plan B exists).
- **A second stdio server instance** (state duplication and cost).
- **Spec drift.** The draft after 2026-01-26 could change the wire format. Pin to the SDK types and negotiate the version in `ui/initialize`.
- **App size.** wry adds little on macOS and Windows; WebKitGTK on Linux is a system dependency (deb, rpm and AppImage need it).
- **Attack surface.** A browser engine in the app process. Each view has its own data store, and the view never gets a zptah IPC handler.

## Open questions for the maintainer

1. Is a second stdio server instance acceptable, or should UIs be limited to HTTP servers until providers expose resource reads?
2. Should S2 (remote, for Claude web and ChatGPT) be on the roadmap at all, given what it reveals to a third-party cloud?
3. Should `ui/update-model-context` be allowed into a Mono's context, or only into normal sessions?
