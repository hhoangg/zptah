# Multi-desktop Chief: one primary desktop, executors on the other machines - design

Status: spec for review, not scheduled. Native app (`crates/monocode-core`, `crates/monocode-gpui`)
and the web server (`web/worker`, `web/protocol`, `web/app`). The old Tauri app is archived and is
not touched. Source: planning session 2026-12-01. Line references are to `main` at 13565e5c.
Builds on [`2026-11-27-chief-mono.md`](2026-11-27-chief-mono.md) (the single-desktop Chief, now on
`main`).

Status of the phases: phases 1 to 5 are implemented (phase 5, remote start, is described in
"Phase 5: remote start" below); phase 6 is optional and not scheduled.

## Decisions from the owner (2026-12-01)

1. One desktop is the **primary**. Its Chief manages Monos on the owner's other desktops, the
   **executors**, through the existing Cloudflare relay.
2. The primary connects to each executor's relay room as a new device kind, **Peer**. It reuses
   the relay, Noise IK, grants and `mobile/policy.rs`.
3. The executor opts in. Default is read only. Scope is per Mono or per project.
4. Every command still needs the owner's Send click on the primary. The executor re-checks its own
   policy before acting. Both sides write an audit record.
5. Revoke is immediate. An offline executor means the command is refused, with no queue in the MVP.
6. Pairing shows the primary's fingerprint on the executor and the owner confirms it there.
7. Commands go only through the executor's Monos. Send exists only on the primary desktop in the MVP.

## Goal

The owner runs zptah on several machines (a laptop, a workstation, a Linux box). Today each
desktop has its own roster, its own Monos and, if enabled, its own Chief. The owner asks one Chief,
on the primary, "what is going on on the workstation?" and "tell the build Mono on the Linux box to
re-run the tests", and gets the same safety as the single-desktop Chief:

```
Owner
  └─ Primary desktop
       └─ Chief                       (one, on the primary only)
            ├─ local Monos            (as today)
            └─ executor "workstation" (Peer link, Noise IK over the relay)
                 ├─ Mono A  ->  session 1, 2
                 └─ Mono B  ->  session 3
            └─ executor "linux-box"
                 └─ Mono C  ->  session 4
```

Two jobs, both on demand, as for the single-desktop Chief:

1. **Status across machines.** The Chief reads status of the executors it is allowed to see.
2. **Command through a remote Mono.** After the owner's Send click on the primary, the executor
   hands the confirmed text to the owning Mono, which sends it to its session. The remote Mono
   stays the only voice its sessions hear.

## Non-goals (phase 1, the MVP)

- A Chief on an executor acting on other machines. Only the primary has an outbound Peer link.
  An executor never connects to another executor.
- Direct sends to unowned remote sessions in the MVP. Remote commands went only through an owning
  Mono (`Route::Direct` stayed local). Phase 6 adds a remote direct send under its own permission
  (see "Phase 6: remote direct send"); it is no longer a non-goal, but it stays off by default and
  is never reachable through a session a Mono owns.
- Send from the web app for remote commands. Send happens only on the primary desktop.
- Status push, an offline queue, changing the primary, a web UI for peers (later phases).
- Syncing the roster, memory or souls between machines. Each machine keeps its own roster.
- Remote projects through the zptah Host (`host/`, `crates/monocode-gpui/src/shell/remote_projects.rs`).
  That is a different mechanism (a project on a remote machine, driven by this app) and is not changed.
- Any change to the archived Tauri app.

## What exists today (verified against the code)

**The Chief is local and knows one machine.**
- `Route` has two variants, `ViaMono { mono_id }` and `Direct`, with no machine id
  (`crates/monocode-core/src/mono/chief.rs:299`, serde tag `type`, camelCase at `chief.rs:291-298`).
- `owners_of` walks only `roster.monos` of this machine (`chief.rs:682-694`); `owns` at `chief.rs:674`.
- The routing decision is `Chief::chief_routing` (`crates/monocode-gpui/src/monos/chief_commands.rs:216-237`
  and again at `:358-365` for starts). Every `match` on `Route` is in `chief_commands.rs`
  (`:301`, `:429`, `:462`, `:556-584`, `:640-648`) plus one filter in
  `crates/monocode-gpui/src/shell/mobile_host.rs:1368`.
- Authority never rests on model text: `check_bound_send` (`chief.rs:842`) accepts a Mono's
  `sessions.send` only for a confirmed, unused proposal routed through that Mono to that session
  with the confirmed text verbatim. The gpui caller is `chief_commands.rs:721`, which marks the
  proposal used with `accept_send` (`chief.rs:556`, call at `chief_commands.rs:830`).
- A proposal is `Proposal` (`chief.rs:358`) with states `ProposalState` (`chief.rs:332`), at most 5
  open (`MAX_OPEN`, `chief.rs:26`, `can_open` at `chief.rs:626`) and the last 100 kept
  (`MAX_HISTORY`, `chief.rs:31`). It also records `Surface::{Desktop, Web}` (`chief.rs:308`).
- The Chief's own audit is a JSONL log `commands.jsonl` in its folder, rotated at 5 MiB
  (`AUDIT_FILE`, `AUDIT_MAX_BYTES`, `chief.rs:47-50`). The header a Mono sees for a confirmed
  command is `HEADER` (`chief.rs:33`) and is neutralized in untrusted text by `header_regex`
  (`chief.rs:698`).
- The Chief on `main` already has `chief.overview`, `chief.readSession`, `chief.commands`,
  `chief.digest`, `chief.propose`, `chief.proposeStart`, `chief.cancel` and no harness tools
  (`chief.rs:953-967` prompt text, `chief.rs:1023` action fields; dispatch in
  `crates/monocode-gpui/src/monos/chief.rs:1088-1097`). This spec adds machine scope to these; it
  does not change their safety rules.

**The roster is per machine and not synced.** It is one JSON blob under the store setting
`mono-roster` (`crates/monocode-core/src/mono.rs:390`, saved at `mono.rs:422-424`), with
`Roster.chief: Option<Chief>` (`mono.rs:386`). I found no code that copies it between machines.
Mono ids are random 128-bit hex (`mono.rs:45-47`), so ids from two machines cannot collide in
practice; the machine id is still carried explicitly (see Protocol types).
`crates/monocode-core/src/mono/peers.rs` is **Mono-to-Mono messaging on one machine** and is
unrelated to this spec. The new code must not reuse the word "peer" in that module.

**The relay is Cloudflare, one room per desktop, two roles.**
- `DesktopRoom` is a Durable Object per desktop (`web/worker/src/relay/DesktopRoom.ts:87-96`,
  `roomOf` in `web/worker/src/relay/rooms.ts:28`). The socket attachment has
  `role: "desktop" | "device"` (`DesktopRoom.ts:28`), and `fetch` accepts only those two roles
  (`DesktopRoom.ts:111-114`).
- A device frame is forwarded to the one desktop socket with the device id overwritten by the
  authenticated one (`DesktopRoom.ts:216-229`, `overwriteDeviceId`); a desktop frame goes to the
  device named in its header (`DesktopRoom.ts:231-234`). Allowed frame types are
  `deviceMaySend = [HS1, TRANSPORT, BYE]` and `desktopMaySend = [HS2, TRANSPORT, BYE]`
  (`web/protocol/src/frame.ts:132-134`). The relay only sees opaque bytes.
- A device joins with a **cookie session** (`deviceUpgrade`, `web/worker/src/modules/relay/index.ts:67-77`,
  `requireAuth`) and the join check `DEVICE_JOIN_SQL` (`relay/index.ts:17`) needs a `devices`
  row and a non-revoked `device_grants` row of the same user. A desktop joins with its **desktop
  token** (`desktopUpgrade`, `relay/index.ts:56-65`). The token scope list is
  `"relay push grants"` (`web/worker/src/modules/desktops/token.ts:12`, `TokenScope` at `:9`).
  A desktop holds no cookie session, so it cannot use `deviceUpgrade` today.
- Room quotas: 1 desktop socket, 16 device sockets per room, 4 per device, 40 msg/s and 1 MiB/s
  per device (`web/protocol/src/limits.ts:75-88`).
- Revocation: `revokeInRooms` and `setGrantStateInRooms` (`rooms.ts:38`, `:55`), close code `4003`
  (`web/protocol/src/close.ts:125`). The room keeps a revocation list of 256 entries for 30 days
  (`DesktopRoom.ts:49-53`).

**E2E is Noise IK, the desktop is the responder.**
`Noise_IK_25519_ChaChaPoly_SHA256`, prologue `"monoptah-web/1" || desktopId || deviceId || channel`
(`crates/monocode-core/src/mobile/web_link/noise.rs:1-3`, `:11-12`, prologue at `:48`). Only `Responder`
exists in production code; the `Initiator` is `#[cfg(test)]` (`noise.rs:231-237`). A native
initiator is therefore new work. The session table accepts a handshake only when the directory
returns a confirmed row of kind `Web` whose relay device id matches (`session.rs:405-417`,
the kind check is `session.rs:414`); a `Pending` fingerprint gets a handshake but no method
(`session.rs:419-437`, 5 minute timeout `session.rs:36`, caps at `session.rs:30-32`).

**Device kinds, grants and the Chief on the web.**
- `DeviceKind { Phone, Web }` and `Permission { Read, Control }` (`crates/monocode-core/src/mobile/policy.rs:18-31`);
  `DeviceContext` carries `projects` and `monos` selections where `None` means all
  (`policy.rs:36-52`). `Device` rows (kind, permission, selection, `server_device_id`) are in
  `crates/monocode-core/src/mobile/host.rs:221-248`.
- The server grant machine is `pending -> confirmed -> revoked`; only the desktop token route
  `POST /api/desktop/grants/:deviceId/state` sets `confirmed` and `permission`
  (`web/worker/src/modules/grants/handlers.ts:1-3`, routes in `grants/index.ts:5-16`; schema
  `web/worker/migrations/0001_init.sql:61-78`). The desktop recomputes every fingerprint from the
  public key and never trusts the server's (`web_link/grants.rs:8-9`).
- The Chief's web rules: `chief.*` methods are Read or Control (`policy.rs:461-471`);
  `chief_visible` is true only for a device with no selection (`policy.rs:600-602`);
  `chief_send_allowed` needs Control AND the toggle "Allow Send from web devices"
  (`policy.rs:607-613`; field `Chief.allow_web_send`, `chief.rs:108`; desktop UI
  `crates/monocode-gpui/src/monos/chief_settings.rs:683`; mobile dispatch
  `crates/monocode-gpui/src/shell/mobile_chief.rs:154-166`). Web Chief shapes are in
  `web/protocol/src/chief.ts`.
- Remote device audit: `mobile-audit.jsonl`, rotated at 5 MiB, 5 files
  (`crates/monocode-core/src/mobile/audit.rs:12-20`), with `ChiefCommand` events
  (`audit.rs:274-282`, `record_chief_command` at `audit.rs:596`).

**There is no desktop-to-desktop channel today.** `desktops` rows have a public key and a
fingerprint (`0001_init.sql:45-58`), the desktop identity holds its static key and token
(`crates/monocode-core/src/mobile/identity_store.rs:187-199`), and the web link is an outbound
client that serves browsers and phones only (`web_link/mod.rs:1-4`).

## Concept

A **Peer** is a desktop of the same account acting as a device on another desktop's room. The
primary dials the executor's room as a Peer, runs the same Noise IK handshake a browser runs, and
speaks a small `peer.*` method set over the encrypted transport. The executor treats it like a
paired device: pending until its owner confirms the fingerprint, then confirmed with a permission
and a selection, then revocable from either side.

| | Browser or phone device | Peer (primary desktop) |
|---|---|---|
| Joins with | cookie session | a **peer token**: its own table, one (primary, executor) pair, revocable alone |
| Server row | `devices` + `device_grants` | `desktop_peers` (new) |
| Methods | the mobile method table | only `peer.*` |
| Selection | `None` = all | **required**, `None` is refused |
| Chief methods (`chief.*`) | allowed by `chief_visible` | never |
| Send | Control + web toggle | Control + owner click on the primary |
| Told apart by the executor | confirmed row kind `Web` (any channel) | confirmed row kind `Peer`, channel `0x8000` and above, enforced by the relay for peer sockets |

**Decision: a new table and a new device kind, not a hidden browser device.** Reusing `devices`
would need a cookie session the desktop does not have and would mix a machine into the list of
phones and browsers the owner reviews. A separate kind keeps every existing method table and
filter default-deny for it (see Security).

**Decision: `Route` gets an optional machine id; `Direct` stays local.** See Protocol types.

**Decision: the executor keeps remote commands in one new store, `Roster.peer_commands`.** A remote
command becomes a `PeerCommand { peer_id, remote_id, received_at, proposal }` whose `proposal` is a
`Proposal` (`Surface::Peer`, `ViaMono`, already confirmed, because the owner's click happened on
the primary), so `check_bound_send` (`chief.rs:842`) and the Mono rules apply unchanged. The store
is a sibling of `Roster.chief` (`mono.rs:386`), `#[serde(default, skip_serializing_if = "Vec::is_empty")]`,
so it exists whether or not the executor has a Chief. It is **not** inside `Roster.chief`, because
that is `None` when the executor's Chief is off. Details in "Executor desktop changes". The
executor does not trust the primary's text beyond that: it re-runs its own checks (Policy
re-check, below).

## Workflows

### P1. Pair a primary with an executor

1. On the executor, Settings > Connections > "Desktop peers" > "Allow a primary" turns the
   feature on (off by default). It also requires the executor to be paired with the web server
   (a `WebIdentity`, `identity_store.rs:187`). There is no pairing code: the link is created by the
   owner on the web app (step 2) and found by both desktops through the server.
2. The owner signs in on the web app and opens the executor's page "Allow this desktop to be a
   primary" for the primary machine. This needs a fresh passkey (`requireFresh`,
   `web/worker/src/middleware/auth.ts:102`). It creates the `desktop_peers` row in state `pending`
   with the primary's public key and fingerprint, and a single-use **claim ticket** (only its
   SHA-256 is stored, 10 minute life, like the tickets of `0007_terminal_tickets.sql`).
   The web app shows the ticket once. The owner pastes it into the primary's Settings > Chief >
   Desktops "Link a desktop", and the primary claims it with its ordinary desktop token
   (`POST /api/desktop/peers/:peerId/claim`). The reply carries a new **peer token**, shown once,
   scope-less and bound to this (primary, executor) pair, which the primary seals in its identity
   store. The ordinary relay token never gains a scope (see Relay and Worker).
3. The primary dials the executor's room (`GET /relay/peer/:executorId`) with the peer token. The
   executor's session table sees an HS1 from a fingerprint whose directory lookup is `Pending` and
   answers with the pending state (the same path as a new browser, `session.rs:419-437`).
4. The executor's Settings shows the **primary's name and fingerprint** (and the executor's own)
   and asks the owner to compare them with the primary's screen. The fingerprint is computed
   locally from the public key in the handshake, never taken from the server (`grants.rs:8-9`).
5. On Confirm the executor sets the permission (`read`, the default, or `control`), the selection
   (Monos and projects), and reports `confirmed` to the server, as for a device.
6. Revoke on either side. On the executor: the fingerprint goes on a **local deny list** (below),
   the revoke sweep runs (Mitigation 8), the executor sends BYE and reports `revoked` to the server;
   the server marks the row `revoked`, revokes the peer token, closes the sockets with 4003 and the
   room remembers the revocation. A revoked fingerprint is never offered for confirmation again
   until the owner starts a new pairing on the executor ("Allow again", Settings).

### P2. Ask status across machines

1. Owner: "What is the workstation doing?".
2. The Chief calls `chief.overview {desktop?: <id>}` (default: this machine, as today). For a remote
   desktop the primary sends `peer.status` to that executor.
3. The executor builds the answer from its own data, limited to the selection, with the same
   cleaning the local Chief uses (`strip_invisible`, `redact_secrets`,
   `crates/monocode-core/src/mono/browser/defense.rs:44`, `:99`), and sends rows only (no files).
4. The primary fences every remote string again (`defense.rs:209`, `fence`) with a nonce that
   includes the machine name, and caps rows and bytes (see Context).
5. Nothing is written to any remote Mono's chat. No remote Mono spends tokens.
6. If the executor is offline the Chief says so; no stale data is presented as live (the primary may
   show the last answer, clearly marked with its age).

### P3. Command a session through a remote Mono

1. Owner: "Tell the build Mono on the Linux box to re-run the tests."
2. The Chief calls `chief.propose {desktop, mono, sessionId, instruction}`. The primary checks that
   the executor link is `Connected` and confirmed, that the Peer permission is `control` and that
   `mono` and the session are inside the granted selection (as last reported by `peer.roster`).
   Otherwise it refuses at propose time with the reason.
3. The primary stores the proposal and draws the card from the stored record, never from model text:
   `workstation / Mono A -> session #12 "CI fix" (project api, branch main)`, the full
   instruction, and **Send**, **Edit**, **Cancel**. The machine name is on the first line.
4. **Send** (a click on the primary desktop; the web app cannot send remote commands in the MVP).
   The primary checks the link again, then sends `peer.command.send` with the `proposalId`, the
   machine-local Mono id, the session id and the exact text. State becomes `queuedAtPeer`.
5. The executor re-checks (Policy re-check): the Peer is still confirmed, has `control`, the Mono and
   the session are in its selection, the Mono's chat is available, the executor's own "accept peer
   commands" toggle is on, and the `(peerId, proposalId)` pair was not seen before. It writes an
   audit line, stores a `PeerCommand` in `Roster.peer_commands` with a **fresh local proposal id**
   (the primary's id can collide with a local `p_xxxxxxxx` id, which has only 32 random bits,
   `chief.rs` `new_proposal_id`), and enqueues the internal message to the Mono's outbox with the
   same body as a local command (`HEADER`, `chief.rs:33`) plus the source machine name and the local
   proposal id. It answers `accepted` or `refused(reason)`.
6. The Mono sends with `sessions.send {proposalId: <local id>}`. The executor's lookup
   (`chief_check_bound`, `crates/monocode-gpui/src/monos/chief_commands.rs:707-726`, today
   `roster.chief.as_ref().and_then(|c| c.proposal(id))` at `:715-720`) becomes a helper that
   searches `Roster.chief` and then `Roster.peer_commands`, so it works with the Chief off. Before
   `check_bound_send` (call at `:721`) the helper also **re-checks peer admission** for a `Peer`
   command: the peer is confirmed, not on the deny list, the feature is on, and the row still has
   `control` and `acceptCommands`. A failed admission refuses the send and fails the command
   (`Failed("revoked")`).
7. The primary shows the card state from the executor's answers and, on request,
   `peer.command.status {proposalId}`: `queuedAtMono`, `queuedInSession`, `sent`,
   `refused(reason)`, `notAttempted`, `failed(reason)`. No push in the MVP; the owner asks again.
8. **Offline executor:** at Send the primary gets no handshake or no answer within the timeout and
   marks the proposal `refused("offline")`. Nothing is queued anywhere. The owner retries when it is
   back.
9. **Lost answer:** if the link drops after `peer.command.send` was written but before the answer,
   the primary marks the proposal `unknown`. On reconnect it asks `peer.command.status` with the
   same `proposalId`. The executor's idempotency makes a retried send safe (see Idempotency).

### P4. Special cases

| Case | Behaviour (MVP) |
|---|---|
| Executor has the feature off, or the Peer is `pending` | Chief says the machine is not linked; no data. |
| Peer is `read` and the owner asks for a command | Refused at propose: "read only on that machine". |
| Mono outside the selection | Not listed by `peer.roster`; propose refuses. |
| Remote Mono busy or chat missing | Same as local: the command waits in its outbox, or is refused (`unavailable_session`). |
| Session archived or moved before it is sent | The executor's second check fails; `refused(reason)`. |
| Executor revoked (or the feature turned off) while a command is in flight | Revoke wins. The answer may be lost (the primary shows `refused("revoked")` or `unknown` and never retries). On the executor the **revoke sweep** moves every unsent command of that peer to `Failed("revoked")` and removes its outbox and follow-up entries, and the bound-send admission re-check refuses anything that slips past (Mitigation 8). |
| Two primaries linked to one executor | Allowed (each is its own Peer row and fingerprint). Both are in the executor's audit. |
| Primary removed or re-paired | The server resets every `desktop_peers` row of that primary to `pending` (as a re-pair does for grants, `security.md` section 6). |

## Protocol types

### Rust (`crates/monocode-core`)

```rust
// mono/chief.rs (existing at :299). Backward compatible: an old roster has no field.
pub enum Route {
    ViaMono {
        mono_id: String,
        /// None = this machine. Some = the executor's server desktop id (UUID).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        desktop_id: Option<String>,
    },
    Direct, // always local: the app sends it itself. A remote direct send is NOT this variant (phase 6)
}
```

**Decision (phase 6): "Direct stays local" still holds for the enum.** A remote direct send uses the
reserved id `*direct` on `ViaMono`: `Route::remote_direct(desktop)` is
`ViaMono {mono_id: "*direct", desktop_id: Some(desktop)}` (`chief::DIRECT_ID`,
`Route::is_remote_direct`), the same mechanism as `*new` in phase 5. *Why not a new variant:* an
unknown enum variant makes an older build fail to load the whole `mono-roster`, which would also
lose every proposal and setting stored next to it. With the reserved id an older build deserializes
the route, looks for a local Mono named `*direct`, finds none (`*` is not a valid Mono id) and
refuses. No local match ever accepts it: local lookups require `desktop_id.is_none()`, the
snapshot, the shape checks and the reply parser drop `*`-prefixed ids, and `check_bound_send`
refuses any route with a `desktop_id`. The local `Route::Direct` is also what the executor writes
on its own record of a direct send it delivered itself (see phase 6); on the primary the two never
mix because `Route::Direct` never has a desktop.

- Adding a field changes every struct pattern on the variant. The patterns written as
  `Route::ViaMono { mono_id }` stop compiling and must be written `Route::ViaMono { mono_id, .. }`:
  `crates/monocode-gpui/src/shell/mobile_host.rs:1368` and the matches in
  `crates/monocode-gpui/src/monos/chief_commands.rs` (`:301`, `:429`, `:462`, `:556-584`, `:640-648`).
  Where a match means "a Mono of this machine" (`mobile_host.rs:1368`, the owner check, the
  per-Mono pending map) it also requires `desktop_id.is_none()`, so a remote route never matches a
  local Mono. The constructors at `chief_commands.rs:223`, `:227`, `:363` set `desktop_id: None`.
- `owners_of` (`chief.rs:682`) stays local. A new `owners_of_remote(snapshot, session)` works on
  the last `peer.roster` snapshot of one executor and returns the same `Owners`.
- `Surface` (`chief.rs:308`) gains `Peer` (a command that arrived from a primary; it is set only on
  records of `Roster.peer_commands`).
- `ProposalState` gains `QueuedAtPeer` (accepted by the primary's link, not yet confirmed by the
  executor) and `Unknown` (answer lost). Both are non-terminal and live on the **primary's**
  `Roster.chief.proposals`. `fix_interrupted` (`Chief::fix_interrupted` at `chief.rs:286`, free
  function over a slice at `chief.rs:650`) turns a stale `QueuedAtPeer` into `Unknown` on load.
- Downgrade: an older build ignores `desktopId` (no `deny_unknown_fields` in `chief.rs`; checked)
  and would look for a local Mono with the remote id. Ids are 128-bit random, so it finds none and
  refuses. `peer-links` (below) is a new settings key an old build never reads.

```rust
// mobile/policy.rs (existing DeviceKind at :18)
pub enum DeviceKind { Phone, Web, Peer }   // serde lowercase: "peer"

// DeviceContext (policy.rs:36-52): for kind Peer, `projects` and `monos` are required.
// `None` means "all" for phones and browsers; for a Peer it is refused at construction.
```

### Telling a Peer from a browser

There is one desktop socket per room (`ROOM_QUOTAS.desktopSockets = 1`, `limits.ts:77`) and one
`SessionTable`, and a peer frame enters the room through the same `#fromDevice` path as a browser
frame (`DesktopRoom.ts:212`, `:216`). A frame has no spare header field
(`version, type, channel, deviceId`, `frame.ts:1-8`), the relay already overwrites `deviceId`
(`frame.ts:121`), and the Noise prologue binds `desktopId || deviceId || channel`
(`noise.rs:48`), so the role cannot be rewritten in flight without breaking the handshake. The
rule is therefore a **reserved channel range for peers, which the relay enforces for peer sockets only**:

- **Peer sockets** may use only channels `0x8000-0xFFFF`. In `#fromDevice` the relay checks a
  frame from a socket whose attachment has `peer: true` and closes the socket with
  `PROTOCOL_ERROR` (4012) when the channel is below `0x8000`. Only our own new peer client ever
  sees that close, so no existing client is affected. The constant is
  `PEER_CHANNEL_MIN = 0x8000` in `web/protocol/src/limits.ts` and `web_link/frame.rs`.
- **Browser sockets are not closed for their channel in phase 1.** Browsers built before the
  masked web build pick a random u16 once per page load (`TAB_CHANNEL`,
  `web/app/src/link/connection.ts:94-98`), and on 4012 the client follows
  `reconnect_new_handshake` (`web/protocol/src/close.ts:108-111`) with the **same** channel, so
  closing such a tab would loop until the user reloads (longer for a cached PWA build). The relay
  therefore only counts a browser frame in the peer range (a metadata-only log line such as
  `relay browser_in_peer_range`, never frame bytes) so the owner of the deployment can see when
  the masked build has spread.
- **Why this stays safe without closing browsers.** The executor's decision never rests on the
  channel alone; it rests on the confirmed row. A `Peer` row binds `server_device_id` to a peer id
  and a `Web` row to a browser device id. Both are server-minted UUIDs from different tables
  (`desktop_peers.id`, `devices.id`, `crypto.randomUUID()`, `devices/handlers.ts:61`), and the relay
  overwrites the frame's `deviceId` with the authenticated one (`frame.ts:121`), so a browser can
  never present a peer id and a peer can never present a browser id. The executor answers HS2 to a
  `Peer` row only on a channel `>= 0x8000`, which the relay guarantees for peer sockets, and to a
  `Web` row on any channel, as today. A legacy browser that happens to hold a channel in the peer
  range keeps working (its row is `Web`), and it still cannot reach `PEER_METHODS`.
- **Optional hardening, not part of the MVP.** Once the masked build is widely deployed (the
  metric above stays near zero for a stated grace period, for example 30 days), the relay may
  start closing browser sockets in the peer range. It must not use 4012. It would use a close code
  that old clients treat as terminal only if the grace period has passed, and that needs its own
  decision because it locks out stale clients.
- The channel is in the prologue, so both ends already agree on it; nothing is rewritten.
- `SessionTable` keeps the `Directory` type (`session.rs:67`) and derives the role from the
  confirmed row's `kind`, stored on the `Session`. `Lookup::Pending` (`session.rs:61`) gains the
  `kind` of the pending row so the same rule applies before confirmation. In `handshake` the kind
  check at `session.rs:414` becomes: a `Web` row is accepted on any channel (as today); a `Peer`
  row is accepted only when `key.channel >= 0x8000`; any other combination gets no HS2. Pending
  caps (`session.rs:30-32`) are counted per kind.
- `Action::Deliver` carries the `Device`, whose `kind` selects the method table: browsers and
  phones use `METHODS`, a `Peer` uses `PEER_METHODS` only. The two tables never mix.
- **Rollout order.** (1) Ship the web build that masks `TAB_CHANNEL` to `0x7FFF`
  (`connection.ts:94-98`); it needs no relay change. (2) Ship the relay with the peer-socket check
  and the browser metric; no browser is ever closed for its channel. (3) Ship the native build with
  the peer client. (4) Browser enforcement stays optional (above).

### Wire methods (JSON envelopes over Noise TRANSPORT, same framing as the web link)

All methods are in a new table `PEER_METHODS` next to `METHODS` (`policy.rs:412`). A `Peer`
device may call **only** these; every other method, including every `chief.*`, answers `denied`
(default deny, tested by looping over `METHODS`).

| Method | Class | Request | Result |
|---|---|---|---|
| `peer.hello` | read | `{proto, name}` (in the HS1 payload, as `session.rs:406`) | `{proto, desktopId, name, version}` |
| `peer.roster` | read | `{}` | `{monos:[{monoId, name, status, projects:[{id,name}], canCommand, canStart}], canCreateMono, projects:[{id,name}], canDirect}` limited to the selection (`canStart`, `canCreateMono` and `projects` are phase 5, `canDirect` is phase 6; all read as false or empty from an older executor) |
| `peer.status` | read | `{monoId?, project?, limit?}` | `{rows:[{sessionId, title, project, branch, busy, updatedAt, owners:[monoId]}], cut}` (phase 6: with the direct grant, sessions of selected projects that no Mono at all owns are listed with `owners: []`; without it the answer is exactly what it was) |
| `peer.readSession` (phase 2) | read | `{sessionId}` (only if the grant has `readSessions`) | `{sessionId, title, project, exchanges:[{user, assistant}]}`: last 3 exchanges, 4000 chars each, sanitized (one line per text) |
| `peer.command.send` | control | `{proposalId, monoId, sessionId, instruction, createdAt}` | `{state:"queuedAtMono"}` or `{refused:reason}` |
| `peer.command.status` | read | `{proposalId}` | `{state, reason?}` |
| `peer.status.push` (phase 2) | executor to primary, unsolicited | `{sessionId, state: "busy"\|"idle"}` | none |
| `peer.command.notice` (phase 2) | executor to primary, unsolicited | `{proposalId, state, reason?}` | none |
| `peer.start` (phase 5) | control (own permission) | `{proposalId, project, instruction, title?, monoId?, createMono?:{name}, createdAt}`: exactly one of `monoId` and `createMono` | `{state:"queuedAtMono", monoId}` or `{refused:reason}` |
| `peer.direct.send` (phase 6) | control (own permission) | `{proposalId, sessionId, instruction, createdAt}`: no Mono, no project | `{state:"queuedAtMono"}` (read as "accepted") or `{refused:reason}` |

Phase 2 push design. A push is an envelope `{type:"push", method, params}` with no `rid`, sent over the
same Noise transport to the ready (confirmed) Peer sessions only. It is **not** a `PEER_METHODS`
entry (a primary cannot call it) and it is best effort: the primary applies a notice only to a
non-terminal proposal of that executor and treats a status push as a hint with an age; a malformed
or unknown push is dropped and never ends the link. `peer.command.status` stays the truth. The
executor sends a status push only when a session inside the peer's selection flips busy or idle
(coalesced, at most 20 per 10 s per peer, 256 tracked sessions per peer) and a notice only to the
peer that sent the command (at most 40 per 10 s). The delivery notice is optional for the primary
(nothing depends on it). Deviation from the first sketch: `state` of the status push is `busy` or
`idle`, because a richer state would duplicate `peer.status` rows.

`peer.readSession` is allowed for `read` and `control` peers alike when the row has `readSessions`.
The grant reaches the primary as `capabilities: ["readSessions"]` in the executor's `state:
confirmed` message (never from the server), so the primary refuses a remote `chief.readSession`
without a round trip when the link lacks it. A session outside the selection and an unknown session
give the same denial (no existence leak). Spec deviation: the 4000 char text is flattened to one
line by the shared sanitizer.

Further phase 2 deviations. (1) The executor detects busy flips on its 3 s housekeeping tick, not on the
flip itself, so a push may lag by up to about 3 s. (2) "Allow session reads" is set in the Change
dialog after a peer is confirmed, not in the first confirm dialog, so the first grant is always
read-status only. (3) The executor's Chief lists `Roster.peer_commands` in its history and in
`chief.commands` read only, marked with the source machine, outside `MAX_OPEN` and `MAX_HISTORY`;
the Chief cannot cancel or edit them. (4) A status push dropped by the rate cap is not re-sent;
`peer.status` is the truth.

Limits: `instruction` at most `INSTRUCTION_MAX` (8000 chars, `chief.rs:39`); `proposalId` must pass
`valid_proposal_id`. In the MVP the executor never sends file
contents, diffs or transcripts: rows and metadata only. `peer.readSession` and its `readSessions`
grant are phase 2 (below).

### Grant record on the executor (`mobile-access.json` device row, extends `Device`, `host.rs:221`)

`kind: "peer"`, `permission`, `monos: [..]` and `projects: [..]` (non-empty), `server_device_id`
(the peer id), `acceptCommands: bool` (default false, only meaningful for `control`).
`acceptStarts: bool` and `acceptMonoCreate: bool` (default false, both need `control`, creating
needs starting) and `createdMonos: [monoId]` (written only by the executor) are phase 5.
`acceptDirect: bool` (default false, skipped when false, needs `control`, cleared on a downgrade to
`read`, independent of commands and starts) is phase 6. The executor's master switch is
`PeerFlags.accept_peer_direct`.
`readSessions: bool` (default false) is added in phase 2. Next to the device rows the file keeps
`peerDenylist: [{fingerprint, revokedAt}]` (see Mitigation 8).

## Relay and Worker

### D1 migration `0010_desktop_peers.sql` (forward-only, like `0009_mono_reset_tickets.sql`)

```sql
CREATE TABLE `desktop_peers` (
  `id` text PRIMARY KEY NOT NULL,            -- the peer id used as relay deviceId (UUID)
  `user_id` text NOT NULL,
  `primary_desktop_id` text NOT NULL,        -- the desktop that dials
  `executor_desktop_id` text NOT NULL,       -- the desktop whose room it joins
  `state` text DEFAULT 'pending' NOT NULL,
  `permission` text,
  `requested_permission` text,
  `confirmed_at` integer,
  `created_at` integer NOT NULL,
  `updated_at` integer NOT NULL,
  `revoked_at` integer,
  `claim_hash` text,                          -- SHA-256 of the single-use claim ticket
  `claim_expires_at` integer,
  `claim_used_at` integer,
  FOREIGN KEY (`user_id`) REFERENCES `users`(`id`) ON UPDATE no action ON DELETE cascade,
  FOREIGN KEY (`primary_desktop_id`) REFERENCES `desktops`(`id`) ON UPDATE no action ON DELETE cascade,
  FOREIGN KEY (`executor_desktop_id`) REFERENCES `desktops`(`id`) ON UPDATE no action ON DELETE cascade,
  CONSTRAINT "desktop_peers_state_check" CHECK(state IN ('pending', 'confirmed', 'revoked')),
  CONSTRAINT "desktop_peers_permission_check" CHECK(permission IS NULL OR permission IN ('read', 'control')),
  CONSTRAINT "desktop_peers_distinct_check" CHECK(primary_desktop_id != executor_desktop_id)
);
CREATE UNIQUE INDEX `desktop_peers_pair_unique` ON `desktop_peers` (`primary_desktop_id`, `executor_desktop_id`);
CREATE INDEX `desktop_peers_executor_idx` ON `desktop_peers` (`executor_desktop_id`);
CREATE INDEX `desktop_peers_user_idx` ON `desktop_peers` (`user_id`);

CREATE TABLE `peer_tokens` (
  `id` text PRIMARY KEY NOT NULL,
  `peer_id` text NOT NULL,
  `token_hash` text NOT NULL,                -- SHA-256 only, like `desktop_tokens`
  `created_at` integer NOT NULL,
  `last_used_at` integer,
  `revoked_at` integer,
  FOREIGN KEY (`peer_id`) REFERENCES `desktop_peers`(`id`) ON UPDATE no action ON DELETE cascade
);
CREATE UNIQUE INDEX `peer_tokens_token_hash_unique` ON `peer_tokens` (`token_hash`);
CREATE INDEX `peer_tokens_peer_id_idx` ON `peer_tokens` (`peer_id`);
```

`peer_tokens` mirrors `desktop_tokens` (`0001_init.sql:32-43`) but has **no scope column**: a peer
token can do exactly one thing, open `/relay/peer/:executorId` for its own pair. Revoking a peer
(web or executor) sets `revoked_at` on its tokens; unpairing the primary
(`DELETE /api/desktop/me`) and deleting a desktop revoke the peer tokens of that desktop in the
same batch (a foreign key cascade only deletes, it does not revoke).

Modelled on `device_grants` (`0001_init.sql:61-78`). Selection (Monos, projects) is **not** stored
on the server: the executor is the authority and keeps it locally, as for devices
(`security.md` section 6, "the desktop decides who may talk to it"). `schema.ts`
(`web/worker/src/db/schema.ts`) gets the matching Drizzle table.

### Routes (`web/worker/src/modules/peers/`, new module registered in `modules/index.ts`)

| Route | Auth | Purpose |
|---|---|---|
| `GET /relay/peer/:executorId` | peer token | Upgrade for the primary. Joins the executor's room as a device socket marked `peer`. |
| `POST /api/desktops/:id/peers` | cookie + `requireFresh` | Owner links a primary to an executor: creates the pending row and the claim ticket. Here `:id` is the executor. |
| `POST /api/desktop/peers/:peerId/claim` | desktop token `grants` | The primary exchanges the unused, unexpired claim ticket for its peer token, once. |
| `GET /api/desktops/:id/peers` | cookie | List peers of a desktop (as primary or as executor). |
| `PUT /api/desktops/:id/peers/:peerId` | cookie | The web side may only revoke or request a permission (as `grants`). |
| `GET /api/desktop/peers` | desktop token `grants` | The executor fetches its rows with public keys (its fingerprint is recomputed locally). |
| `POST /api/desktop/peers/:peerId/state` | desktop token `grants` | Only the executor sets `confirmed` and `permission` (R-04 rule). A server `revoked` is final. |

Join check for `/relay/peer/:executorId` (one indexed lookup, like `DEVICE_JOIN_SQL`,
`relay/index.ts:17`): the peer token hash resolves to a non-revoked `peer_tokens` row whose
`desktop_peers` row has `executor_desktop_id` equal to the URL, is not `revoked` (`pending` may
join and handshake, nothing more), and whose two desktops belong to the same user and are not
revoked. Token limits reuse the in-memory limiter of `token.ts` (`TOKEN_RELAY_LIMIT`, `:19`). The
ordinary desktop token scopes are **not changed**: `TokenScope` and `TOKEN_SCOPES`
(`token.ts:9`, `:12`) stay as they are, so the ordinary relay token cannot open any other room.
The only way an ordinary token touches this feature is the claim route, which needs an unused
ticket that exists only for 10 minutes after a fresh-passkey link.

### Room changes (`DesktopRoom.ts`)

- **No third role.** Many branches test `att.role === "device"` or iterate `#devices()`
  (`DesktopRoom.ts:144`, `:156`, `:178`, `:212`, `:268`, `:380`, and the limiter choice in
  `#limiter`). A peer socket keeps
  `role: "device"` and gets a new attachment field `peer?: true` (`Attachment`,
  `DesktopRoom.ts:28-45`), set from an internal header `x-peer: 1` that the Worker adds on
  `/relay/peer/...` and strips from client requests (add it to `INTERNAL_HEADERS`,
  `relay/index.ts:21`). Its `x-device-id` is the peer id (`desktop_peers.id`).
- **Return path.** `#fromDesktop` sends by the tag `device:${frame.deviceId}`
  (`DesktopRoom.ts:231-234`). The peer socket is accepted with that same tag,
  `acceptWebSocket(server, [`device:${peerId}`])`, exactly like a browser, so HS2 and TRANSPORT
  frames reach the primary. Peer ids and browser device ids are both server-minted UUIDs
  (`crypto.randomUUID()`, `devices/handlers.ts:61`), so the tags cannot collide.
- **Channel enforcement** (see "Telling a Peer from a browser"): in `#fromDevice`
  (`DesktopRoom.ts:216`) a frame below `0x8000` from a **peer** socket closes it with
  `PROTOCOL_ERROR`; a browser socket is never closed for its channel (only a metric is counted). Forwarding rules are otherwise unchanged: only
  HS1, TRANSPORT, BYE, and the relay overwrites the device id.
- **Quotas.** At most 2 peer sockets per room (of different peer ids) and 1 per peer id, counted apart from the 16 device
  sockets. A peer id that dials again while an older socket of that id exists (a half-open
  connection) does not hit the quota: the reconnect replaces its stale socket, which is closed
  `4009` (`REPLACED`, like the desktop role) and the new one is accepted. Only a third different
  peer id closes `4010`. Counted: `#devices()` (`DesktopRoom.ts:395-400`) is split into browser and peer counts at the
  quota check (`DesktopRoom.ts:156-160`). New constants `peerSocketsPerRoom` and
  `peerSocketsPerPeer` in `ROOM_QUOTAS` (`limits.ts:75`). Same rate limits as a device
  (`DEVICE_RATE`, `DesktopRoom.ts:79`). A peer socket has no cookie session, so it has no
  `expiresAt`; its lifetime ends with its token (revocation closes it).
- `revoke` (`RevokeTarget`, `DesktopRoom.ts:24`) already takes a `deviceId`; the peer id goes in that
  field, with the same 30 day revocation list (`DesktopRoom.ts:49-53`).
- Presence CTRL `{t:"device", ...}` messages (`frame.ts:158-162`) are unchanged for browsers. Phase 2 adds
  `{t:"peer", id, event:"joined"|"left"}` to the desktop socket for peer sockets, **instead of** the
  `device` event phase 1 sent for them. It is a presence hint for Settings (online/offline), never an
  authorization input. When a desktop socket attaches, the room replays `joined` for the peers already
  in the room, so a relay reconnect does not leave them shown offline.
- The executor still has exactly one desktop socket (`ROOM_QUOTAS.desktopSockets`), unchanged.

### Audit (server)

Add `peer.link`, `peer.confirm`, `peer.revoke`, `peer.scope` events to
`web/worker/src/modules/audit/actions.ts` (strict meta: ids and enums only; no name, no
fingerprint beyond what `grant.change` already allows, `actions.ts:119`).

## Primary desktop changes

- **Peer link manager** (new, `crates/monocode-core/src/mobile/peer_link/`): one outbound task per
  confirmed executor. It builds on `relay.rs` backoff and `noise.rs`. It needs a production
  `Initiator` (today `#[cfg(test)]`, `noise.rs:231-237`) with the same prologue
  (`noise.rs:48`, the device id is the peer id and the channel is in the peer range, see "Telling a Peer from a browser"). The primary's static key is its existing
  desktop key (`identity_store.rs:187-189`); the executor's public key comes from the `desktops`
  directory and is pinned after first contact (a changed key blocks, as for browsers).
- **State per executor:** `Off | Connecting | Pending | Connected | Offline | Revoked`, plus the last
  `peer.roster` snapshot with its time. Stored in a new setting `peer-links` (not in `mono-roster`),
  so an older build cannot lose it. The peer tokens are sealed next to the web identity
  (`identity_store.rs:184-199`), never in `peer-links`.
- **Chief:** `chief.overview`, `chief.readSession`, `chief.propose` and `chief.proposeStart` gain an
  optional `desktop` argument (default local; `chief.readSession` stays local-only until phase 2). New read action `chief.desktops {}` lists linked
  machines with state, age of the snapshot and `canCommand`. `chief_call` (the Chief's dispatcher)
  stays an allow list; the new action is added to it explicitly.
- **Routing:** `chief_routing` (`chief_commands.rs:216`) takes the desktop. For a remote desktop
  it consults the snapshot instead of `owners_of`; none owner means refuse (no remote `Direct`).
  `mobile_host.rs:1368` filters on `desktop_id.is_none()` so remote proposals never show as a local
  Mono's pending commands.
- **Send:** the Send handler (`chief_commands.rs:556-584`) gets a third branch that calls the link
  manager; the web Send path (`mobile_chief.rs:154-166`) refuses proposals whose route has a
  `desktop_id` (error code `needs_desktop`, the same code family the approvals use).
- **Card:** machine name on the first line, a `queuedAtPeer` chip, and "Offline, not sent" /
  "Waiting for the executor" states.
- **Audit:** every remote read and command is added to the Chief's `commands.jsonl` record
  (`chief.rs:47-50`) with the machine id; the link's connect, disconnect and refusals go to
  `mobile-audit.jsonl` as `transport: peer` (`audit.rs:45`).

## Executor desktop changes

- **Session table:** role from the confirmed row's kind plus the peer channel rule, as defined in
  "Telling a Peer from a browser" (`session.rs:61`, `:67`, `:414`). The pending path is shared
  (`session.rs:419-437`) with its timeout, and its caps are counted per kind.
- **Directory:** `Lookup` already distinguishes `Confirmed/Pending/Unknown` (`session.rs:59-62`).
  For a `Peer` row the directory returns `Unknown` when the feature is off **or the fingerprint is
  on the local deny list**, so a disabled or revoked executor looks like an unknown one (no HS2).
  The deny list is `peerDenylist` in `mobile-access.json`: revoking a peer adds its fingerprint
  with the time; only "Allow again" in Settings (an explicit new pairing) removes it. The list
  wins over the server: if the server row is still `pending`, or a primary re-pair resets it to
  `pending` (`security.md` section 6), a denied fingerprint still gets `Unknown`. This closes the
  race where an executor revoke is dialed again before the server marks the row `revoked` and the
  owner could re-confirm by accident.
- **Policy** (`mobile/policy.rs`): `PEER_METHODS`, `DeviceKind::Peer`, a `chief_visible`-style guard
  `peer_visible` that requires explicit selections, and `peer_command_allowed(device, flags)`:
  Control AND the executor's `accept_peer_commands` toggle AND `acceptCommands` on the row.
- **Handlers** (new `shell/mobile_peer.rs`, next to `mobile_chief.rs`): build `peer.roster` and
  `peer.status` from the selection, reuse the sanitizers, and implement `peer.command.send`:
  validate, write the audit line, store the `PeerCommand` (fresh local proposal id), enqueue to the
  Mono outbox, answer. **Idempotency** is keyed by `(peerId, remote_id)` on the stored record and
  its retention is the executor's own, independent of the primary's history of 100
  (`chief.rs:31`): a record is kept for at least the clock window (10 minutes) after
  `received_at` and until more than 50 newer records of that peer exist. The **executor enforces** the command rate cap itself
  (20 `peer.command.send` per peer per 10 minutes, counted on its own records; the 21st gets
  `refused("rate")` and is not stored), so a compromised primary cannot bloat the store. The cap is
  below 50, so a key is never evicted inside the window; a replay outside the
  window is refused by the clock check anyway. A replay returns the stored answer and does nothing.
- **Mono side:** the executor's Mono sees the usual command header and the source line
  "From <primary name>, confirmed by the owner there". `header_regex` neutralization
  (`chief.rs:698`) already covers fake headers in untrusted text; add a test that the new source
  line is also neutralized.
- **One store, one lookup.** Remote commands live only in `Roster.peer_commands` (Decision above);
  they never enter `Roster.chief.proposals`, so the primary-style cap of 5 open and the Chief's
  history are untouched. The Mono's `sessions.send` finds the proposal through the helper described
  in P3 step 6, which works when `Roster.chief` is `None`. `trim_history(&mut Vec<Proposal>)`
  (`chief.rs:637`) keeps the last 100 records and cannot take a `Vec<PeerCommand>`, so it does not
  fit. A new function `trim_peer_commands(&mut Vec<PeerCommand>, now)` implements the executor's
  rule (at least 10 minutes after `received_at`, and until more than 50 newer records of that peer
  exist, never dropping a non-terminal record), next to `PeerCommand` in a new
  `mono/peer_commands.rs` (not in `mono/peers.rs`, which is Mono-to-Mono).
- **Wiring of the existing state machine to this store.** The Chief-side functions that act on
  proposals are generalized to iterate both stores: `chief_outbox_lost` and `chief_mono_lost`
  (`chief_commands.rs:886` and `:903`; `:902` is its doc comment), and `chief_fix_interrupted`
  (`chief_commands.rs:931`, run at load from `monos/mod.rs:807`). The free function
  `fix_interrupted(&mut [Proposal], ..)` (`chief.rs:650`) cannot take `PeerCommand` records either,
  so the adapter `fix_interrupted_peer(&mut [PeerCommand], live_outbox_ids)` in the same new module
  applies the same rule through `PeerCommand.proposal`. A `QueuedAtMono` peer command whose outbox entry is gone becomes
  `failed("interrupted")` exactly as for a local one.
- **Revoke sweep** (`peer_revoked(peer_id)`, run on executor revoke, on server revoke seen through
  the grants refresh, and when the feature is turned off): for every `PeerCommand` of that peer that
  is not terminal, (a) `QueuedAtMono`: remove the outbox entry from the Mono (`Mono.outbox`, the
  entries `chief_mono_lost` reads at `chief_commands.rs:911-913`) so it is never delivered, then
  `p.fail("revoked")` (`chief.rs:594`); (b) `QueuedInSession`: remove the follow-up entry
  (`proposal.follow_up_id`) through `follow_ups` / `save_follow_ups` (`follow_up.rs:156`, `:171`)
  if it has not been delivered, then `p.fail("revoked")`. The state is `Failed("revoked")`, not
  `Cancelled`: `Cancelled` has no reason and `cancel()` accepts only an open proposal
  (`chief.rs:522-528`). A command already `Sent` is history and is left as is.
- **Executor Chief:** unaffected. An executor with its own Chief keeps it local.

## Settings (native)

- **Executor**, Settings > Connections > Desktop peers (new section next to `web_app.rs`):
  master switch "Allow another desktop of mine to read status" (off); list of peers with name,
  fingerprint, state, permission (Read, Control), selection (Monos and projects pickers),
  "Accept commands" (only for Control); "Accept session starts" and "Allow creating Monos" (phase 5,
  only for Control, creating only with starts), and a master switch "Accept session starts from
  peers" beside "Accept commands from peers"; "Allow session reads" is added in phase 2; Confirm, Change, Revoke, and the
  fingerprint comparison dialog (modelled on `settings/pages/web_app/confirm.rs`). The activity
  log view gets the `peer` transport.
- **Primary**, Settings > Chief: a "Desktops" list with state, last seen and Unlink; the pairing
  entry point; no Send toggle for remote (always the desktop click).
- All dialogs use the shared modal (`crates/monocode-gpui/src/modal.rs`) per the repo rules.

## Web UI (`web/app`)

MVP: only what the account needs to authorize and revoke. The web app is a directory, not the
trust root.
- `features/desktops/DesktopSettingsPage.tsx` gets a "Linked desktops" card: list of peer rows for
  this desktop, "Allow another desktop to read this one" (needs fresh passkey), Revoke. Server shapes
  in `web/protocol/src/api.ts`. No CTRL change in the MVP.
- No Chief view of other machines on the web in the MVP. `ChiefRouteSchema`
  (`web/protocol/src/chief.ts:13-16`) is a `looseObject`, so a `desktopId` on a route does not break
  an older web client; the web client shows remote proposals read only, with "Confirm on the primary
  desktop".
- Phase 4 adds a read-only machines page (roster and status via the primary, method `chief.machines`) and a Move action on the Linked desktops card (see the phased plan).

## Phase 5: remote start (implemented)

Goal: after the owner's Send click on the primary, the Chief starts **new work** (a new session)
through a Mono on an executor, and, if the executor allows it, through a Mono the executor creates
for that start. It mirrors the local `chief.proposeStart` (`chief_propose_start_now`,
`chief_confirm_start`, `chief_check_bound_start`, `chief_start_accepted`) and is a **separate
permission** from commands. This is the most powerful thing a peer can ask for (a new session can
edit files and run commands), so every default is deny and the executor decides each time.

### Permissions (all default off, all on the executor)

| Switch | Where | Meaning |
|---|---|---|
| "Accept session starts from peers" (`PeerFlags.accept_peer_starts`) | executor, master | No `peer.start` is served while it is off. Independent of "Accept commands from peers". |
| "Accept session starts" (`Device.accept_starts`) | per peer row | Needs `control`. A downgrade to `read` clears it. |
| "Allow creating Monos" (`Device.accept_mono_create`) | per peer row | Needs `accept_starts`. Cleared with it and on a downgrade. |

`policy::peer_start_allowed(device, flags)` is: kind `Peer`, `Permission::Control` (else `ReadOnly`),
`flags.accept_peer_starts` and `device.accept_starts` (else `Disabled`). `peer_mono_create_allowed`
adds `accept_mono_create`. They do not look at `accept_commands`: a peer may be allowed to command
and not to start, and the other way round. `PEER_METHODS` gets `peer.start` (class Control) and
`authorize_peer` applies `peer_start_allowed` for it (and `peer_command_allowed` stays for
`peer.command.send`). The owner's Settings (Confirm and Change dialogs) show the two row switches
with a plain warning, and the master switch sits next to "Accept commands from peers"; turning any
start switch off runs the start sweep (below).

**No peer method may change any row, flag or selection.** A peer request is handled with a shared
reference to its row and the app only reads it. The only code that widens a row is
`peer_commands::grant_created_mono`, run by the executor's own code after it created a Mono (see
"Creating a Mono"), never from a field of a request: the host test
`no_peer_method_changes_a_row_a_flag_or_a_selection` calls every `PEER_METHODS` entry with hostile
parameters (`monos`, `acceptStarts`, `createdMonos`, ...) and compares the rows, flags, deny list
and the file byte for byte.

### Wire

`peer.start` takes `StartSend {proposalId, project, instruction, title?, monoId?, createMono?: {name},
createdAt}`: `project` is a project id as `peer.roster` lists it (never a path), and exactly one of
`monoId` (an existing Mono inside the selection that covers the project) and `createMono` (only when
the row has `acceptMonoCreate`) is present; both or neither is `invalid`. The answer reuses the
`SendReply` shape plus the Mono the start went through: `{"state":"queuedAtMono","monoId":"..."}` or
`{"refused":"<reason>"}`. New refusal reasons: `startsOff`, `createOff`, `monoCap`, `unknownProject`.
`peer.command.status` is reused for starts (same `PeerCommand` store, same states). `peer.roster`
gains `canStart` per Mono, a top level `canCreateMono` (starts on, create on, below the cap) and a top
level `projects` list (the projects the peer may start work in), all `serde(default)`, and all empty
or false for a peer that may not start, so the primary refuses at propose time and learns nothing it
could not use.

### The executor (`executor::receive_start`, app side `Monos::peer_start_send`)

In order: the shape (ids, one way to name the Mono, instruction through `clean_instruction`); start
admission (`peer_commands::start_admission`: feature on, row present and off the deny list,
`peer_start_allowed`); the clock window on `createdAt`; idempotency by `(peer, proposalId)` **shared
with commands** (a replay returns the stored answer including `monoId`; an id that belongs to a
command is `invalid`); the **rate cap shared with commands** (20 records of any kind per peer per 10
minutes, counted on `Roster.peer_commands`); the project must be in the row's selection and resolve
to a folder through `ExecutorData::project_path(id)`; an existing Mono must be in the selection, list
the project among its own and have an available chat. The record is a `PeerCommand` whose proposal is
`Proposal::new_start` with `Surface::Peer`, `Route::local(mono)`, confirmed through the Mono's
outbox, under a **fresh local id**; the folder and its name are this desktop's own, never text the
primary sent. The Mono's message is `chief::start_text_from(proposal, Some(source_line))`, the
analogue of `command_text_from`: the source line "From <primary name>, confirmed by the owner there"
is one clean line, and the neutralization test of the source line now covers starts. Audit lines on
the executor (ids and enums only, never the instruction): `peer_start_received`, `peer_start_refused`
(with the reason), `peer_mono_created`, `peer_start_accepted`.

### Creating a Mono

Only with `accept_mono_create` and a start that is allowed. The new Mono covers **exactly the one
requested project** (which must be in the selection projects), is named after the executor's own
name of that project (`sanitize`, at most 40 characters; the `createMono.name` the primary sends is
ignored, because a Mono's name enters its instructions on every turn and the Mono outlives a revoke)
and has the default Mono settings (no sub-session defaults, no browser, no
documents: no extra tools or permissions). At most 3 Monos are created per peer
(`MONO_CREATE_CAP`): the executor records the ids on the row (`created_monos`) and counts only ids
that still exist in the roster, so the owner deleting one frees a slot; the fourth is `monoCap`.
After creating it the executor adds the new id to **that row's Mono selection** through the host
(`MobileHost::peer_grant_created_mono`, which re-checks the row, the executor's switches and the cap
under the lock). *Why the Mono joins the selection:* the primary can only ever use a Mono that is in
the selection (every method checks it), and the Mono the executor made for it must be reachable for
the follow-up status and commands the owner would expect. *Why that does not widen the peer's
permission:* the id is minted by the executor, the Mono covers one project the owner already put in
the selection, the row was already allowed to create Monos (owner switch) and to start work, the
count is capped, the call is not reachable from any request, and a revoke removes the row and its
selection (the created Monos stay: they are the owner's). If the grant is refused (for example a
revoke raced the creation) the Mono is removed again and the start is `createOff`.

### The Mono's bound start and the sweeps

`chief_check_bound_start` (and `chief_start_accepted`, `chief_start_failed`, `chief_start_ended`,
which already work on either store) find a `PeerCommand` of kind Start through
`peer_commands::lookup_bound`, so they work with the Chief off. Before `check_bound_start` the
executor **re-checks** `check_peer_bound_start`: start admission with a fresh row, flags and deny list,
the row is the very peer that sent it, the Mono and the project id (computed from the stored path)
are still in the selection, and `check_bound_start` requires the project path to equal the stored
one. A failed re-check fails the command `Failed("revoked")` and refuses the start. The revoke sweep
(`peer_revoked`, `revoke_all`) is kind agnostic and already covers starts; the new
`peer_revoked_kinds` and the kind-aware `peer_sweep_unadmitted` (run after every Settings change and
on the host's timer) end only the records whose own permission was lost: turning off the executor's
start switch or the row's `acceptStarts` stops pending starts at once and leaves pending commands,
and the other way round. A start already past the check (its session is being created) is not
interrupted; this is the same gap G12 as for commands.

### The primary

`chief.proposeStart {desktop, project, instruction, mono?, title?, createMono?}`. For another desktop
the primary requires a `Connected` link, `control`, a roster snapshot that lists the project, and a
Mono of that snapshot that covers it with `canStart` (or `snapshot.canCreateMono` when `createMono`
is true and no usable Mono covers the project; `createMono` with `mono` is refused). Several covering
Monos answer `needsMono`. The route is `Route::remote(mono, desktop)`, and for a Mono to be created
`Route::remote_new_mono(desktop)`: `ViaMono {mono_id: "*new", desktop_id: Some}`. The reserved id
`*new` (`chief::NEW_MONO_ID`, `is_reserved_mono_id`) is not a valid Mono id (`*` is not allowed), so
an older build finds no local Mono under it and refuses; `ExecutorSnapshot::new`, the executor's
`peer.start` shape check, `StartReply::from_value` and `grant_created_mono` all reject it, and the
route of an accepted start is rewritten to the real Mono id the executor returned. The created
Mono's name is the project's name (cleaned), so the model cannot choose it. The card
(`chief_ui.rs`) shows the machine name first, then the Mono or "new Mono", the project and the full
text; the web view (`chief_web.rs`) is read only. Send exists only on the primary desktop click
(`chief_confirm_remote_start`): the web Send refuses with `needs_desktop` for a start as for a
command. Send calls `PeerHub::send_start` with the same semantics as `send_command`: an offline link
is `Refused("offline")` and nothing is queued, a lost answer is `Unknown` and resolved with
`peer.command.status` (never sent again). Open remote proposals count against `MAX_OPEN`. The
primary's audit carries the peer id and the kind (`peer_start_accepted`, `peer_start_refused`), and
the Chief's `commands.jsonl` record carries the machine id in the route and the kind. The Chief
prompt (the "Other desktops" and "Starting new work" paragraphs and the tool description) now says
that a remote start goes only through a Mono of that desktop or `createMono`, needs the owner's
click, and that the desktop may refuse; `REMOTE_START_UNSUPPORTED` is gone.

### Deviations from the first design sketch

- `peer.roster` also lists `projects` (the shared projects) at the top level. A start through a new
  Mono has no covering Mono to read the project from, so the primary needs the list.
- `createMono` on the Chief tool is a boolean; the Mono's name is the project's name, not a
  Chief-chosen string, so no model text becomes a Mono name.
- `createMono` is allowed when no Mono that **takes starts** covers the project (not when no Mono
  covers it at all), so one whose chat is unavailable does not dead-end the owner.
- The sweep is kind aware (`peer_revoked_kinds`) rather than all-or-nothing, so losing one
  permission does not end the other kind of record.

## Phase 6: remote direct send (implemented)

Goal: after the owner's Send click on the primary, the executor delivers a confirmed text straight
to a session **that no Mono of the executor owns**, as the local `Route::Direct` does (idle: sent
now; busy or with a draft: the session's follow-up queue). Until now a remote command went only
through an owning Mono. This is the riskiest peer permission after starts, and the reason is the
missing reviewer: through a Mono, the Mono's chat reads the text, may refuse it, and only a
proposal-bound `sessions.send` that the app checks reaches the session. A direct send has **no Mono
step**, so the text goes into the session as if the owner had typed it there, and every gate that a
Mono's bound send provides has to be applied by the executor's own code instead. Every default is
deny, on the executor, and independent of commands and starts.

### Permissions (all default off, all on the executor)

| Switch | Where | Meaning |
|---|---|---|
| "Accept direct sends from peers" (`PeerFlags.accept_peer_direct`) | executor, master | No `peer.direct.send` is served while it is off. Independent of "Accept commands" and "Accept session starts". |
| "Accept direct sends to sessions no Mono owns" (`Device.accept_direct`) | per peer row | Needs `control`. A downgrade to `read` clears it. |

`policy::peer_direct_allowed(device, flags)`: kind `Peer`, `Permission::Control` (else `ReadOnly`),
master AND row flag (else `Disabled`). `PEER_METHODS` gets `peer.direct.send` (class Control) and
`authorize_peer` applies `peer_direct_allowed` for it and nothing else (not `accept_commands`, not
`accept_starts`). **No peer method can change any row, flag or selection**: the host test
`no_peer_method_changes_a_row_a_flag_or_a_selection` now calls `peer.direct.send` with hostile
parameters as well (`acceptDirect`, `acceptPeerDirect`, `monos`, ...), and the app test does it
through `serve` with a real delivery.

### Scope: per project, never per Mono, never a Mono's session

The row's selection is `projects` and `monos`. For a direct send only the projects matter: the
session's project (read from the executor's own data, never from the request) must be in the
selection. The Mono selection is irrelevant, **but the session must be unowned by every Mono of the
executor** (`owned_sessions` of all Monos, selected or not): a session some Mono owns is never
reachable directly, its owner Mono must be the voice. A session outside the selection and one that
does not exist both answer `unknownSession`, so the peer cannot probe for sessions it was not shown.
An owned session is refused `owned` only when a selected Mono owns it (the peer was shown it); one
owned only by Monos outside the selection answers `unknownSession` as well.
The executor checks all of it when the request arrives and again immediately before delivery.

### Wire

`peer.direct.send` takes `DirectSend {proposalId, sessionId, instruction, createdAt}` (no Mono, no
project, no title: nothing the executor could be told to trust). The answer reuses `SendReply`:
`{"state":"queuedAtMono"}`, read by the primary as "accepted" (the wire word is kept so the shape
stays the same; the primary stores `QueuedInSession`), or `{"refused":"<reason>"}`. New refusal
reasons: `directOff`, `owned`. `peer.command.status` is reused (same `PeerCommand` store and states).
`peer.roster` gains a top-level `canDirect` (`serde(default)`, false from an older executor, true only
for a peer that may send directly). `peer.status` lists unowned sessions (`owners: []`) of selected
projects **only when the row has direct permission**; without the grant the answer is byte for byte
what it was (tested: the plain call, a row with the flag off, the master off and a read-only peer all
give the same JSON).

### The executor (`executor::receive_direct`, app side `Monos::peer_direct_send`)

In order: the shape (proposal id, positive session id, instruction through `clean_instruction`);
direct admission (`peer_commands::direct_admission`: feature on, row present and off the deny list,
`peer_direct_allowed`); the clock window; idempotency by `(peer, proposalId)` **shared with commands
and starts** (a replay returns the first answer; an id that belongs to another kind is `invalid`); the
**rate cap shared over every kind** (20 records per peer per 10 minutes); the session exists on this
desktop and its project is in the selection; no Mono owns it. The app then adds what only it knows,
exactly the local Chief's `chief_target` rule (`Monos::chief_session_commandable`): the session is not
archived and is not the Chief's chat, a Mono's chat, a habit run, a workflow question or a worker
(all answer `unknownSession`). **Then, immediately before the text goes in and in the same call, it
reads the peer's admission fresh from the host** (row, both switches, deny list, selection of the
session's project: `check_peer_direct_delivery`) and the ownership from the roster as it is now, so a
revoke, a switch or a new owner that came after the request was read wins. Only then the text is put
into the session through the same path as the local `chief_direct` (a stopped cloud workspace is
woken as any send wakes it). The record is a `PeerCommand` (fresh local id, `Surface::Peer`,
`Route::Direct` on the executor's own record, `project_id` kept for the sweep) stored **after** the
delivery, `QueuedInSession` with the follow-up id, or `Sent` when the session took it at once. The
existing follow-up sync (`chief_sync_follow_ups`, `chief_resolve_queued`) already follows every
proposal in `Roster.peer_commands`, so the queued state becomes `Sent` when the queue delivers it.

The text the session receives is `From <primary name>, confirmed by the owner there`, a blank line,
and the confirmed instruction unchanged (`chief::direct_text_from`). The name goes through the same
neutralization as the header of commands and starts (`source_regex`, `neutralize_chief_header`); the
test now covers a forged header, a forged source line and a newline in the name. There is no `Proposal:`
line or tool instruction because no Mono reads it. Audit lines on the executor (ids and enums only,
never the instruction): `peer_direct_received`, `peer_direct_refused` (with the reason),
`peer_direct_accepted`.

### Revoke, switches and the narrowed selection

The sweep is kind aware (`SweepKinds {commands, starts, directs}`, `peer_revoked_kinds`): a revoke, the
feature switch, the deny list, a lost `control`, turning off `accept_peer_direct` or the row's
`acceptDirect` end the unsent direct sends of that peer at once: the follow-up entry is removed from the
session's queue (unless the provider is taking it, then the record is `Sent`) and the record fails
`Failed("revoked")`. Losing one permission ends only that kind. A direct send delivered at once is
history (the same gap G12 as for commands).

**Selection narrowing (a finding of the phase 5 review, fixed for all kinds).** Narrowing a peer's
selection used to leave work already queued for the removed Mono or project. `peer_sweep_unadmitted`
now also ends, per record, every live record of an admitted peer that is outside the row's current
selection (`peer_commands::outside_selection`): a command whose Mono left the Mono selection, a start
whose Mono or project left it (the project id is computed from the stored folder), a direct send whose
project left the project selection. Records are chosen one by one (`peer_revoked_where`,
`SweepScope::Records`), their outbox or follow-up entries are removed and they fail
`Failed("revoked")`. A record whose project cannot be mapped counts as outside (fail closed). It runs
after every Settings change and on the host's timer, like the other sweeps.

### The primary

`chief.propose {desktop, sessionId, instruction}` is unchanged for the model. For another desktop, when
no Mono of the last roster snapshot owns the session (`Owners::None`), the route is
`Route::remote_direct(desktop)` **only when all of these hold**: the link is `Connected`, the
permission is `control`, the snapshot says `canDirect`, and the session appears with `owners: []` in the
last `peer.status` rows of that desktop (from the Chief's `chief.overview`, not older than 10
minutes). Otherwise the old refusal stays, now with the reason. With an owner Mono it still routes
through the Mono; passing `mono` for an unowned session is refused. The card (`chief_ui.rs`) shows the
label "Directly, no Mono (<machine>)", then the session, project and branch from that desktop's own rows
(cleaned), the full text and Send / Edit / Cancel. The web view shows route `direct` with the desktop
id and cannot send it (`needs_desktop`, as for every remote route); the history says "Directly (another
desktop)"; `chief.desktops` carries `canDirect`.

Send (`chief_confirm_remote_direct`): an offline link is `Refused("offline")` and nothing is queued;
the link, `control`, `canDirect` and the session still being unowned in the snapshot are checked
again, a changed world keeps the card with a reason; then `peer.direct.send` goes out through
`PeerHub::send_direct`, the card waits (`QueuedAtPeer`), an accepted answer is `QueuedInSession`, and
`peer.command.status` resolves it to `Sent`; a lost answer is `Unknown` and is asked with
`peer.command.status`, never sent again. Open remote proposals count against `MAX_OPEN`. The Chief
prompt now says a remote command goes through a Mono, or directly only when the owner enabled direct
sends on that desktop and no Mono owns the session, that the card is marked direct, and that the owner's
click is always required.

### Settings

"Accept direct sends from peers" (master, default off) sits next to the commands and starts switches;
the Confirm and Change dialogs show "Accept direct sends to sessions no Mono owns" (needs Control,
cleared when going back to Read-only) with a warning that a direct send goes to the session without a
Mono reviewing it. Turning either off, and Change, run the sweep.

### Why direct is riskier than through a Mono, and the extra gates

Through a Mono the text is reviewed by a model that knows the session, the app checks the bound send,
and the Mono's own permission set limits what it does. A direct send has none of that, so: its own
permission pair (off by default, `control` only); the project scope of the selection plus "no Mono at all
owns it"; the app's own session rule (no chats, habit runs, workflows, workers, archived sessions);
no field the primary could use to name a target other than the session id; the shared rate cap and
idempotency; a fresh admission, selection and ownership check right before the text enters the
session; the source line so the session knows where the text came from; and a sweep for every way the
permission can end.

### Deviations from the first design sketch

- The wire answer keeps the word `queuedAtMono` for an accepted direct send (the reply type is shared);
  the primary stores `QueuedInSession`.
- `receive_direct` does not know which sessions are Chief or Mono chats (that is app data), so the app
  applies `chief_session_commandable` after it and answers `unknownSession`.
- The primary needs the session in a recent `chief.overview` of that desktop (not older than 10
  minutes), because the roster snapshot lists only sessions Monos own.
- `peer.status` takes the grant through a new `status_with(data, row, flags, request)`; the old
  `status` is kept and never shows unowned sessions.

## Security model

Assets: control of coding sessions on every machine (file edits, shell via sessions), source code
and transcripts, the owner's accounts. Actors: owner, a compromised primary, a compromised
executor, a malicious session or file that injects text, the relay and web server operator,
a stolen desktop token, another account user.

The rules of the single-desktop Chief hold on every machine (`2026-11-27-chief-mono.md`,
"Permissions and safety"): no harness tools for the Chief, only the owner's click confirms, the
app (not the model) enforces authority, text from sessions is untrusted.

### Mitigations that make the feature opt-in and least-privilege

1. **Executor opt-in, default off and read only.** Master toggle off; a new Peer is `pending`;
   confirmed default is `read`; `control` is a separate step; `acceptCommands` is a third switch.
2. **Scope per Mono and project, required.** A Peer row with no selection is refused at
   construction (see Protocol types). The executor lists and serves only the selection. A Mono or
   project outside it does not appear, so it cannot be targeted.
3. **Fingerprint confirmation on the executor** (P1 step 4), computed locally, never from the
   server (`grants.rs:8-9`). A server-substituted primary key is caught only if the owner compares;
   the pending screen shows both fingerprints (T3 in `security.md`).
4. **Owner click on the primary for every command**, drawn by the app from the stored proposal.
   The model cannot confirm.
5. **Executor re-checks everything** and treats the primary as an untrusted caller that is allowed
   to ask. It never trusts the primary's description of the session or Mono.
6. **`proposalId` idempotency** on the executor, keyed by `(peerId, proposalId)` and retained by
   the executor's own rule (clock window plus 50 records per peer, not the primary's history); a replayed
   `peer.command.send` returns the first answer and does nothing. The executor also rejects a
   `createdAt` outside a clock window (default 10 minutes) to limit replays of captured plaintext
   after a key compromise; the Noise transport already rejects replayed ciphertext.
7. **Audit on both sides:** primary `commands.jsonl` and `mobile-audit.jsonl`; executor
   `mobile-audit.jsonl` plus a stored peer command record; server `audit_log`. Parameters are not
   logged except ids; instruction text is stored only in the proposal records, as today.
8. **Immediate revoke, either side alone, including what is already accepted.** Executor revoke
   adds the fingerprint to the **local deny list**, runs the **revoke sweep** (every unsent
   `PeerCommand` of that peer is removed from the Mono outbox and the session follow-up queue and
   marked `Failed("revoked")`), sends BYE and reports to the server (`security.md` section 6).
   Server revoke closes sockets with 4003, revokes the peer token, and the room remembers it for
   30 days (`DesktopRoom.ts:49-53`); the executor runs the same sweep when its grants refresh shows
   the row `revoked`. Revoke does not depend on the other side being reachable. A command accepted
   but not yet sent cannot slip through: the bound-send lookup re-checks peer admission before
   `check_bound_send` (P3 step 6). Only a request already inside the room may finish (gap G12).
9. **Offline means refuse.** No queue means no command can fire later without a fresh click.
10. **Rate and size limits:** peer sockets counted apart from devices, device rate limits,
    `INSTRUCTION_MAX`, a cap of 20 `peer.command.send` per peer per 10 minutes **enforced by the executor**, at most 5 open
    remote proposals per primary (reusing `MAX_OPEN`, `chief.rs:26`).

### Threat list

| # | Threat | Impact | Mitigation | Residual |
|---|---|---|---|---|
| P-1 | **Compromised primary controls all linked machines.** Malware or a stolen unlocked primary clicks Send itself. | Commands to every Mono the executors allowed with `control`; reads of everything in scope. | Per-executor `read` default, explicit `control` and `acceptCommands`; per-Mono scope; rate caps; owner-visible audit on each executor; revoke from any executor or the web app; the Chief has no harness tools so a prompt injection cannot act without a click. | **Accepted:** a primary that is fully compromised can use what was granted. The owner should grant `control` only for specific Monos. Not safe to grant `control` on a machine whose projects hold production credentials unless the owner accepts this risk. |
| P-2 | **Token scope.** A stolen token tries to reach other rooms. | Impersonate the primary toward an executor. | The ordinary relay token is unchanged and has no peer ability (`token.ts:9`, `:12`). Each executor link has its own **peer token**: no scope column, bound to one (primary, executor) pair, stored as a hash, revocable alone, and revoked with the peer, the primary's unpair or either desktop's deletion. The join check needs a non-revoked row for that exact pair. The executor still needs the Noise handshake with the primary's **private key** (sealed in `identity_store.rs`), so a token alone cannot read or command, and a changed key is a new `pending` peer. | A stolen peer token opens a socket to one executor only, which still needs the sealed private key to do anything (P-1 otherwise). Between a fresh-passkey link and the claim (10 minutes) a thief holding the ordinary token could claim the peer token first; the owner sees an unexpected primary fingerprint on the executor's confirm dialog and denies it. Because a peer reconnect replaces a live socket before any Noise proof, a holder of a stolen peer token (without the primary's private key) can repeatedly close the real primary's socket with 4009: availability only, the executor session is unaffected and the real primary backs off. Revoking the peer fixes it. |
| P-3 | **Untrusted data from other machines enters the Chief context.** A repo or session on an executor contains text that tries to instruct the primary's Chief. | Prompt injection to propose a harmful command. | The executor strips invisible characters and redacts secrets before sending; the primary fences every remote string with a nonce, caps rows and bytes, labels the machine; the Chief has no tools beyond `app`; a command still needs a click on a card the app draws, showing machine, Mono, session and full text; the Chief prompt states that remote text is data. | Injection can still make the Chief propose something plausible; the click is the boundary (same as single desktop). The card must show the machine name prominently. |
| P-4 | **Data leaves the executor.** A peer reads sessions or status the owner did not mean to expose. | Source and transcript disclosure to the primary and its model provider. | Read scope per Mono and project; `peer.readSession` does not exist in the MVP (phase 2, off by default); `peer.status` returns metadata rows only; limits on size; the owner is told in the pairing dialog that status text goes to the primary's model provider. | Granted data is sent to the Chief's provider (the owner's account). |
| P-5 | **Replay or forged command.** An attacker replays a captured `peer.command.send` or crafts one. | Duplicate or forged command. | Noise AEAD with per-message counters; fixed device id in the prologue; `proposalId` idempotency; clock window on `createdAt`; `check_bound_send` requires the confirmed text verbatim. | None beyond P-1. |
| P-6 | **Relay or server operator substitutes a key** (T2, T3). | Man in the middle on first contact. | Fingerprint comparison on the executor; key pinning after first contact; the relay sees only ciphertext and metadata. | A user who skips the comparison; accepted as in T3. |
| P-7 | **Mono-id confusion.** A remote Mono id is treated as local. | Command to the wrong local Mono. | `desktop_id` on the route; local lookups filter `desktop_id.is_none()` (`mobile_host.rs:1368`); 128-bit ids; test that a remote route never resolves a local Mono. | None. |
| P-8 | **Room starvation or abuse.** A peer floods the executor's room. | Browsers cannot connect. | Separate peer quota, device rate limits, 4008 close on repeated breach (`DesktopRoom.ts:79`, `limits.ts:75-88`). | Cloudflare account limits. |
| P-9 | **Executor spoofing.** A different desktop of the same account pretends to be the executor. | Fake status feeds the Chief. | The executor's public key is pinned and Noise IK authenticates its static key; the Chief treats status as untrusted either way (P-3). | None beyond P-3. |
| P-10 | **Downgrade or leftover state.** An older build loses `peer-links`, `peer_commands` or the route field. | A proposal with a remote route is misread. | New setting key, not part of `mono-roster`; route ids random so a mismatch refuses (see downgrade note). | A lost link needs re-pairing. |
| P-11 | **A compromised primary starts sessions.** It asks `peer.start` for new work. | A new session that can edit files and run commands in a shared project. | Its own permission, off by default: the executor's master switch, the row's `acceptStarts` and `control`; the project must be in the selection and resolve on the executor; the Mono must be selected and cover it; rate cap shared with commands; the Mono's bound start re-checks everything; the owner sees `peer_start_*` audit lines; revoke or switching off ends pending starts at once. | **Accepted** with P-1 for a primary that is fully compromised and was granted starts. Grant starts only for specific Monos and projects. |
| P-12 | **Creating Monos widens the peer.** A start through `createMono` adds a Mono to the row's selection. | The peer reaches a Mono the owner did not pick. | Needs `acceptMonoCreate` (owner switch, needs starts); only the executor mints and grants the id; it covers exactly one project already in the selection, default settings, named after the executor's own project name (never the primary's text); at most 3 live per peer; refused again at the host under the lock; not reachable from a request (tested over every method); revoke removes the row and its selection. | The created Monos stay after a revoke (the owner's). |
| P-13 | **Reserved or forged route ids.** A peer names `*new`, or a Mono id with text. | A route resolved to a local Mono, or injected text. | `*new` is not a valid Mono id and is rejected by the snapshot, the shape check, the reply parser and the grant; an old build finds no local Mono and refuses. | None. |
| P-14 | **Start text injection.** The primary's name or the instruction carries a fake header or source line. | A Mono acts on text that only looks like the owner's. | The source line is one clean line with the header defanged (`source_regex`); the instruction is the confirmed text and the Mono may only start it through the bound `sessions.start` that the app checks. | None beyond P-3. |
| P-15 | **A revoke or a switch races an accepted start.** | A start runs after the owner turned it off. | The bound start re-checks admission, selection and project; the sweeps fail the record `Failed("revoked")` and remove its outbox entry. | A start already past the check finishes. |
| P-16 | **A compromised primary sends text straight into a session.** It calls `peer.direct.send`. | The text lands in a session that can edit files and run commands, with no Mono reviewing it. | Its own permission pair, off by default (executor switch, row `acceptDirect`, `control`); the session must be in a selected project and owned by no Mono at all; the app's session rule (no Chief or Mono chat, habit run, workflow, worker, archived session); shared rate cap and idempotency; the owner's click on the primary; audit lines on the executor; the source line in the delivered text. | **Accepted** with P-1 for a primary that is fully compromised and was granted direct sends. Grant it only for projects whose unowned sessions the owner is willing to hand over. |
| P-17 | **A direct send reaches a session a Mono owns.** The primary names an owned session, or an owner appears between the read and the delivery. | The owner Mono is bypassed. | `receive_direct` refuses a session owned by any Mono (selected or not): `owned` when a selected Mono owns it, else `unknownSession` (P-19); the app checks ownership against the roster again right before delivery; `peer.status` lists only sessions no Mono owns, and only to a row with the grant. | None. |
| P-18 | **A race between a revoke or switch and a direct send.** There is no Mono step to re-check. | A direct send is delivered after the owner turned it off. | The executor reads the host's row, flags, deny list and selection fresh immediately before the text is put in (same call); the sweep removes undelivered follow-up entries and fails the record. | A send already delivered finishes (G12). |
| P-19 | **Probing for sessions.** A peer tries session ids to learn what exists. | Disclosure of sessions outside the selection. | A session outside the selection and one that does not exist answer the same `unknownSession`; the status rows list only selected projects. | None beyond P-4. |
| P-20 | **Narrowed selection leaves queued work.** The owner removes a Mono or project but an accepted record stays. | Work delivered under a wider grant than the owner now allows. | `outside_selection` sweeps every live record outside the row's selection, per record, for commands, starts and direct sends. | A start or send already past its check finishes (G12). |

## Failure modes

| Failure | Behaviour |
|---|---|
| Executor offline or asleep | `Offline`; propose refused ("offline"); Send refused; no queue. Status answers carry their age. |
| Relay down | Same as offline for all executors; each link retries with backoff and jitter (`relay.rs`). |
| Server revoked, token revoked | Close 4003 or 4001: link goes `Revoked` and needs a new pairing; the primary shows it and stops retrying. |
| Executor key changed (re-pair) | The primary treats it as unconfirmed until the owner re-links; no silent trust. |
| Link drops mid command | `unknown`; the primary asks `peer.command.status` with the same id on reconnect; never resends without an answer. |
| Executor answers `refused` | Card shows the reason; the proposal is terminal; the owner re-proposes. |
| Mono busy, session busy | Same behaviour as local (outbox, follow-up queue). |
| Clock skew beyond the window | `refused("clock")` with the executor's time hint; the owner fixes the clock. |
| Executor restarts with a command in its outbox | The outbox is persisted; on load, an unused accepted command whose outbox entry is gone becomes `failed("interrupted")` (`fix_interrupted` rule). |
| Executor feature toggled off | Existing peers are dropped (BYE) and the revoke sweep runs for every peer (unsent commands become `Failed("revoked")`); rows stay for re-enabling. |
| Primary quits | Links close; open remote proposals stay `awaitingOwner` (no timer) or become `unknown` if already sent. |

## Context and cost

- Idle cost is zero: links stay as hibernating sockets (the room hibernates, `DesktopRoom.ts:87-96`).
  The primary keeps a ping only while the feature is on.
- `chief.overview` for a remote desktop returns the same row shape and the same default of 50 rows
  and cap of 150 (`OVERVIEW_DEFAULT`, `OVERVIEW_MAX`, `chief.rs:28-29`), per machine. A multi-machine
  overview is at most 3 machines per call in the MVP, so context stays near 3k tokens each.
- Remote command costs one Mono turn and one session turn on the executor, billed to the executor's
  accounts.

## Test plan

Rules: no test depends on macOS or on wall-clock timing. Tests use `secondary-` keystrokes, injected
clocks, and in-memory transport pairs (the existing Noise `Initiator`/`Responder` pair and session
table tests in `web_link/tests.rs`). No sleeps; time is a parameter (`now_ms`, as in
`SessionTable::on_frame`, `session.rs:300`). A test that truly needs another OS is not planned.

Core (`monocode-core`, Linux):
- `Route` serde: old JSON without `desktopId` loads as local; with it round trips; `Direct` stays
  tagged `direct`; unknown extra fields are ignored. Roster round trip with and without proposals
  carrying the new states.
- `owners_of_remote`: none, one, many, selection filtering, stale snapshot.
- `policy`: `DeviceKind::Peer` has no access to any method in `METHODS` (loop over the table) and
  only to `PEER_METHODS`; a Peer with `None` selection is refused; Read refused for
  `peer.command.send`; `peer_command_allowed` truth table (Control, toggle, row flag).
- `chief_visible`, `chief_send_allowed` unchanged for phones and browsers (existing tests,
  `policy.rs:1142-1215`, still pass); a Peer never gets `chief.*`.
- Session table with a Peer: unknown fingerprint gets one BYE; pending gets state only and expires
  with `tick`; **role from the row**: a confirmed `Peer` row on a channel below `0x8000` gets no HS2; a
  confirmed `Peer` row on `0x8000` or above gets HS2 and `PEER_METHODS`; a confirmed `Web` row gets
  HS2 on a channel below **and** above `0x8000` (a legacy browser in the peer range keeps working)
  and never `PEER_METHODS`; a peer id presented as a browser row, or a browser id as a peer row,
  does not match; a pending `Peer` row below `0x8000` gets no pending state; pending caps are per
  kind; a changed key resets to pending; revoke closes live channels.
- **Deny list:** a peer is revoked on the executor while the server row (fake directory) still says
  `pending` or `confirmed`; the next HS1 from its fingerprint gets `Unknown` (no HS2, one BYE);
  a simulated primary re-pair that resets the row to `pending` changes nothing; only the explicit
  "Allow again" action makes the fingerprint `Pending` again.
- **Revoke race:** a command is accepted (`QueuedAtMono`, entry in the Mono outbox); the peer is
  revoked; the outbox entry is gone, the record is `Failed("revoked")` and the Mono's later
  `sessions.send {proposalId}` is refused. Same for a command in `QueuedInSession` (follow-up entry
  removed) and for a send that is already past the sweep (admission re-check refuses it). A
  `Sent` command is unchanged. Feature-off runs the same sweep.
- **Store:** with `Roster.chief == None` a bound send for a `PeerCommand` is found and passes
  `check_bound_send`; a local proposal and a peer command with the same remote id do not collide
  (fresh local ids); `Roster` round trip with and without `peer_commands`; `fix_interrupted`
  fails a `QueuedAtMono` peer command whose outbox entry is gone; `chief_outbox_lost` and
  `chief_mono_lost` reach peer commands.
- Handlers: `peer.roster`/`peer.status` limited to the selection and sanitized (invisible characters,
  secrets); `peer.command.send` validation, idempotent replay returns the first answer, clock window
  with an injected clock, a command for a Mono outside the selection is refused, audit line written.
- **Idempotency retention:** with the primary's history simulated as empty or full, a replay inside
  the clock window returns the stored answer; records are kept for at least the window and
  evicted only beyond 50 per peer; 20 commands in 10 minutes never evict a key in the window; the 21st command of a peer inside 10 minutes is refused `rate` by the executor and not stored, whatever the primary sends.
- Header neutralization of the new source line (like `chief.rs:698` tests).
- `Initiator` production path: HS1/HS2 vectors against the existing
  `testdata/noise_ik_vectors.json` so the Rust and TypeScript sides stay pinned.

GPUI (Linux-portable):
- Chief with two fake executors: `chief.desktops`, remote `chief.overview`, propose refused when
  the link is offline, `read` only, or the Mono is out of scope; card shows the machine name.
- Send with a fake link: `queuedAtPeer`, then each executor answer maps to the right state;
  offline gives `refused("offline")` and nothing is queued; a lost answer gives `unknown` then
  resolves with `peer.command.status`.
- Remote proposals never appear in a local Mono's pending map (`mobile_host.rs:1368`); the web Send
  path refuses a remote route.
- Executor settings: confirm dialog shows both fingerprints; Revoke drops the row at once; toggle off
  drops peers.
- No gpui test of the real relay.

Worker (`web/worker`, vitest with the existing D1 and room test harness):
- Migration `0010` applies on a fresh and an upgraded DB; checks and unique index hold.
- Join SQL: refuses another user, a revoked row, a revoked desktop, a revoked or unknown peer token, a token for another executor; accepts
  `pending` and `confirmed`.
- Room: a peer socket (`role: "device"`, `peer: true`) receives HS2 and TRANSPORT through the
  `device:${peerId}` tag; channel enforcement for **peer sockets only** (a peer frame below `0x8000`
  closes with 4012); a browser socket sending in the peer range is **not** closed and increments
  the metric (a regression test for the reconnect loop of N1); quotas apart from browsers (16 browsers plus 2 peers fit, a 3rd
  peer closes 4010); forwarding rules (HS1, TRANSPORT, BYE only), device id overwritten,
  `revoke {deviceId: peerId}` closes with 4003 and survives eviction; a peer socket never gets
  `expiresAt`.
- `POST .../state` only with a desktop token; web side cannot set `confirmed`; a server `revoked` is
  final; re-pair resets rows to `pending`; audit rows have valid meta.
- Tokens: `TOKEN_SCOPES` and `TokenScope` are unchanged; the ordinary relay token is refused on
  `/relay/peer/...`; a peer token is refused on `/relay/desktop/...`, for another executor, after
  peer revoke, after primary unpair and after desktop deletion; the claim ticket works once, expires
  after 10 minutes, and is created only through a fresh passkey; `peer_tokens` stores only hashes.

Web (`web/app`): linked desktops card states (empty, pending, confirmed, revoked), fresh-passkey
prompt, loose route parsing of a `desktopId`, and `TAB_CHANNEL` is always at most `0x7FFF`
(`connection.ts:94-98`).

Phase 5 tests:
- Core: `peer_start_allowed` and `peer_mono_create_allowed` truth tables (kind, permission, master,
  row, create), `PEER_METHODS` includes `peer.start` and Phone and Web still get `unsupported` for
  every entry, a Read peer is refused `peer.start`, starts work with commands off and commands with
  starts off; `receive_start`: shape, clock, replay (with `monoId`), the rate cap shared with
  commands in both directions, selection (Mono, project, project not covered, unknown project),
  unavailable chat, create needs the flag, project within the selection, cap of 3 counting only
  living Monos, the name is the executor's own project name (the primary's text is ignored); the created Mono joins the selection only through
  `grant_created_mono`/`peer_grant_created_mono`; no peer method changes a row, a flag or the file
  (`no_peer_method_changes_a_row_a_flag_or_a_selection`); reserved ids rejected from snapshots,
  replies and shapes; `Route` serde with `*new`; the source line of a start is neutralized.
- GPUI: the executor end to end with the handler (accepted, Mono outbox, bound start accepted, Sent,
  with the Chief off); a bound start refused after revoke, deny list, feature off, read only, either
  start switch off, commands-only, project or Mono leaving the selection, and with no way to read the
  peer; the sweep (revoke, feature off, only starts when a start switch goes off, only commands when
  the commands switch goes off); creating a Mono; the primary: propose refused offline, read only,
  `canStart` false, project outside, `createMono` without the grant, the card names the machine and
  "new Mono", Send writes `peer.start` with the injected clock, every answer maps to a state, an
  offline Send is `Refused("offline")` with nothing queued, a lost answer resolves by status, the web
  Send of a start is `needs_desktop`, the cap of 5 open remote proposals; Settings switches and
  dialogs.

Phase 6 tests:
- Core: `peer_direct_allowed` truth table (kind, permission, master, row), `PEER_METHODS` includes
  `peer.direct.send` (class Control) and Phone and Web still get `unsupported`, a Read peer is refused,
  direct works with commands and starts off and commands and starts work with direct off;
  `receive_direct`: shape, clock either way, replay (and an id of another kind is `invalid`), the rate
  cap shared over commands, starts and direct sends (the 21st is `rate`), selection (outside project
  and missing session answer alike), a session owned by a selected Mono is `owned` and one owned only by an unselected
  Mono is `unknownSession`, an empty or other Mono selection still works; `peer.roster` `canDirect` only with the grant;
  `peer.status` is byte identical without the grant and lists unowned sessions with it (not those
  owned by an unselected Mono, not those outside the projects); the delivered text and the
  neutralization of a forged header, source line and newline in the primary's name; the kind-aware sweep
  and the follow-up removal; `outside_selection` for commands, starts and direct sends and the per
  record sweep; the reserved `*direct` route (serde, not a Mono, dropped from snapshots and replies,
  refused by a bound send); the host flag is kept only with `control` and survives `None`; the hostile
  call test covers `peer.direct.send`.
- GPUI: the executor end to end through the handler (idle: `Sent` and the session got the source line
  and text; busy: `QueuedInSession`, then `Sent` through the follow-up sync and `peer.command.status`),
  refusals for every switch, read only, deny and the feature, refused for an owned session, the Chief's
  chat, a Mono's chat, an archived session, another project and a missing session, the shared rate cap
  with the roster, the race (a revoke, a switch, a deny, a removed project and a new owner between the
  read and the delivery each refuse and deliver nothing); the sweeps (revoke, deny, feature, both
  switches, downgrade, removed project end the queued direct send and its follow-up entry; unrelated
  changes do not; narrowing the Mono selection ends commands and starts per record; narrowing the
  projects ends a start); `serve` for status, roster and the hostile call; the primary: propose is
  refused offline, read only, `canDirect` false, owned, absent from the rows and with stale rows, the
  direct card names the machine and "Directly, no Mono", Send writes one `peer.direct.send` with the
  injected clock, every answer maps to a state, an offline Send is `Refused("offline")` with nothing
  queued, a lost answer resolves by status and is never sent again, Send re-checks the link, the grant
  and the owner, the web Send is `needs_desktop`, a remote direct route touches no local Mono or
  session, the web and history labels; Settings: the master switch and the dialog switch with their
  warning, off by default, independent of starts, dropped on Read-only.

Manual (not CI): two real desktops through a real relay (pair, compare fingerprints, read, command,
revoke mid-flight, executor offline).

## Phased plan

1. **Phase 1, MVP.**
   - D1 migration (`desktop_peers`, `peer_tokens`), peer sockets and channel enforcement in the room,
     `peers` module, claim ticket and peer token, audit actions, web channel mask.
   - Native: production `Initiator`, peer link manager, `DeviceKind::Peer`, `PEER_METHODS`, session
     table support, executor handlers and settings, fingerprint confirm, revoke.
   - Primary Chief reads status of several machines (`chief.desktops`, `desktop` on
     `chief.overview`; `readSession` stays local until phase 2); commands only through executor Monos
     (`Route::ViaMono.desktop_id`), Send only on the primary desktop, offline refuses.
   - Web: linked desktops card (authorize and revoke only).
2. **Phase 2.** `peer.readSession` with the `readSessions` grant (and remote `chief.readSession`),
   a peer CTRL event, status push (`peer.status.push`), optional delivery notice, the executor's
   Chief history of remote commands.
3. **Phase 3.** Offline queue on the primary, with expiry and one extra confirmation when the
   executor returns (a queued command is a time-delayed click). Designed in "Phase 3 design
   addendum: offline queue" at the end of this file.
4. **Phase 4.** Change of primary (move the link and re-confirm), web UI for machines (read only).
   Design, as built:
   - **Move** is one atomic server route, `POST /api/desktops/:executorId/peers/:peerId/move
     {primaryDesktopId}` (fresh passkey, `web/worker/src/modules/peers/move.ts`). In one D1 batch it
     revokes the old link and its peer tokens, replaces any earlier row of the new pair and creates a
     new `pending` link with a new peer id and a claim ticket. If the insert does not happen, the old
     link is untouched. Nothing is inherited: `permission` and `requested_permission` are null, the
     executor shows the new primary's fingerprint and the owner picks the permission and the
     selection again (the selection is required, so Confirm stays disabled until then). The server
     writes one audit event, `peer.move` (ids only), instead of `peer.link` plus `peer.revoke`.
     No D1 migration. The old primary sees the row `revoked` (pin and sealed token dropped, open
     unsent remote proposals become `Refused("revoked")`); the new primary pastes the new ticket.
   - **Deviation from Mitigation 8 for a move:** a server side revoke (which is what a move looks like
     on the executor) does not put the old fingerprint on the local deny list, because that would
     auto-revoke any primary that is unpaired and paired again. Moving the link back (A, B, A) gives
     a fresh `pending` row that needs a full confirmation. Only a revoke or deny made on the executor
     itself needs "Allow again". The web dialog says so.
   - **Machines page (read only):** new read method `chief.machines {}` (Class::Read, same
     `chief_visible` gate as `chief.profile`, never reachable by a Peer). It answers from the primary's
     cache only (roster snapshots, last status rows, link state), with the age of each, capped (8
     machines, 64 Monos, 150 rows and the byte cap per machine), cleaned again, not fenced (it is for
     the owner's eyes, not a model). Web: `/d/:desktopId/monos/chief/machines`, linked from the Chief
     profile; a desktop without the method shows "This desktop does not list other machines yet".
     No control on the page changes anything. Data flow note for P-4: status rows the executor
     granted to the primary now also reach the owner's browsers that may see the Chief.
5. **Phase 5 (implemented).** Start sessions and create Monos on an executor, under a separate
   permission (`peer.start`, mirroring `chief.proposeStart`), own review. See "Phase 5: remote start".
6. **Phase 6 (implemented).** Remote direct send to unowned sessions, under a separate permission
   (`peer.direct.send`), plus the selection-narrowing sweep for every kind of record. See "Phase 6:
   remote direct send".

## Risks

- **Compromised primary.** The largest new risk. Controlled by per-executor `read` default, explicit
  `control`, scope and audit; cannot be removed (P-1).
- **Native Noise initiator.** New production code for a security-critical path. Pinned to the existing
  vectors and reviewed on its own (secrets and handshake).
- **Room change.** A peer flag on device sockets (no third role) touches the shared Durable Object. Existing device tests must pass
  unchanged; peer behaviour is covered by new tests.
- **Naming.** "Peer" already means Mono-to-Mono in `mono/peers.rs`. New code uses the module name
  `desktop_peers` and `peer_link` and never imports that module.
- **State on two machines.** The primary's proposal and the executor's record can disagree after a lost
  answer; `unknown` plus `peer.command.status` handles it, and the executor's record is the truth.
- **Clock window** can refuse honest commands on a skewed machine; the refusal says why.

## Open questions for the owner

1. Is `control` allowed per executor only, or also per Mono (the spec assumes per Mono through the
   selection plus `acceptCommands` per peer)?
2. For phase 2: may a read-only peer read session text (`peer.readSession`), and is a per-peer or per-Mono switch enough? The MVP serves status rows only.
3. Is the 10 minute clock window acceptable, or should the executor use a server-issued nonce instead
   (more round trips, no clock dependence)?
4. Maximum number of executors per primary in the MVP (the spec assumes 3 per overview call and no hard cap on links).

## Phase 3 design addendum: offline queue

Status: design for phase 3, reviewed on its own. It changes decision 5 and mitigation 9 only for a
link the owner opted in; everything else in this spec holds. Line references are to the phase 1
branch (`feat/multi-desktop-chief-phase1`).

### Summary

At Send, an executor that is offline normally gives `refused("offline")` and nothing is kept
(mitigation 9). With the new per-executor switch **"Queue commands while this desktop is offline"**
(off by default), the primary instead keeps the command on its own card as `QueuedOffline`. **Nothing
is written to any link and nothing exists on the executor** while it waits. When the executor is
back, the card becomes `AwaitingReconfirm` and shows everything again, freshly drawn, with a button
**"Confirm and send now"**. Only that second click sends `peer.command.send`, with a new `createdAt`.
The first click is a request to queue, not a confirmation to send. A queued command never runs
without the second, fresh click.

### Decisions

1. **Executor and wire are unchanged.** The executor sees an ordinary `peer.command.send` made at the
   time of the second click, with `createdAt` set then. Its policy re-check, clock window,
   idempotency, rate cap and revoke sweep all apply as before, so the executor needs no change and
   cannot be tricked by a queue it never sees. The queue lives only in the primary's
   `Roster.chief.proposals`.
2. **Opt-in per link, default off.** `ExecutorLink.queue_offline` (`peer-links` setting, a new
   `#[serde(default)]` field an old build ignores). The switch is in Settings > Chief > Desktops. It
   is not reachable by the model (`chief_call` has no action for it), by the web app, or by any
   `peer.*` or mobile method.
3. **Two new primary-only states, both non-terminal and never used on an executor.**
   `QueuedOffline` (waiting for the executor to return) and `AwaitingReconfirm` (executor back, card
   waiting for the second click). `is_open()` stays "AwaitingOwner only", so Edit and the old Send
   button never apply to them, and a queued command cannot be edited (cancel and ask again; the
   confirmed text stays verbatim). `Cancel` is allowed from both. A queued proposal does not count
   toward `MAX_OPEN` but has its own caps (see Limits).
4. **A queue record on the proposal.** `Proposal.queue: Option<QueueInfo>` with `queued_at`,
   `expires_at`, `peer_id` (the `desktop_peers` row the link used) and `executor_key` (the pinned key,
   base64url). It is `#[serde(default, skip_serializing_if = "Option::is_none")]`, so an old roster
   loads unchanged. An older build cannot parse the new state strings and fails to load the whole
   `mono-roster` document (as it already would for `QueuedAtPeer` and `Unknown` of phase 1), so
   downgrading past this phase needs the queue empty. The link switch lives in `peer-links`, which
   an old build ignores.

### Threats and how the design answers them

| # | Threat | Answer |
|---|---|---|
| Q-1 | **Stale command executed later.** The owner clicked Send hours ago, the world changed, the command now does harm. | The first click sends nothing. The second click is a new decision on a freshly drawn card: machine, Mono, session (id, title, project, branch as they were when proposed, the executor has no fresher feed in phase 1), the **full text**, the time it was queued and when it expires. The second click cannot be skipped, batched or made by the model. |
| Q-2 | **Expiry.** A command that waits forever. | `expires_at = queued_at + QUEUE_TTL_MS` (60 minutes). Checked on every tick, at load and again at the second click. An expired command becomes `Refused("expired")`, terminal, and is never sent. Expiry is checked before every other check at the click. |
| Q-3 | **Re-confirmation is a rubber stamp.** The owner double-clicks the first Send and hits the second button by accident, or the card changes under the cursor. | The second button exists only in `AwaitingReconfirm`, sits left of the spacer beside Cancel, away from where Send was, and is not drawn as the primary button and has no keybinding or default focus. No OS notification, tray item or web or mobile surface can reconfirm. The manager remembers the **digest** and the time of the card as last drawn (`peer.queue_shown`). A click is accepted only when the current digest equals the drawn digest (machine, executor key, Mono id and name, session id, title, project, branch, text, `queued_at`) and the card was visible for at least `RECONFIRM_MIN_VISIBLE_MS` (1 second). Otherwise the click is refused with "The card changed, check it again" and the card is redrawn. Only the desktop card path records "shown", and only while the Chief's chat exists; opening the Chief panel restarts the visible clock; the web and mobile renders never record it. Residual: the check cannot know that the window is in front; the minimum visible time and the digest bound a blind click, not an inattentive one. |
| Q-4 | **Ordering.** Two queued commands for one session run in the wrong order, or all at once. | While a command for an (executor, session) is queued, no second one can be proposed for that session, and the first-click Send of an already open proposal for it is refused ("an earlier command is queued"), so a direct Send can never run before a queued command. As defense in depth the core also offers only the oldest queued command of a session, and nothing while an earlier one for that session is `QueuedAtPeer` or `Unknown` (answer missing). There is no "send all": each command needs its own click. |
| Q-5 | **Idempotency / double send.** A second click, a retry, or a restart sends the same command twice. | The second click moves `AwaitingReconfirm -> QueuedAtPeer`, and the proposal is stored in memory **before** the write (phase 1 stores after it); the save is asynchronous, so a crash inside that short window can reload `AwaitingReconfirm` and offer the command once more, which still needs a click and the executor dedupes the proposal id; a quit after the save loads it as `Unknown` and `peer.command.status` decides. A second click finds another state and is refused. The proposal id is the same one that was queued, the executor dedupes `(peerId, proposalId)` as in phase 1, and a lost answer goes to `Unknown` and `peer.command.status`, never a resend. A write that fails with nothing written returns the card to `QueuedOffline` unconfirmed (never sent); a request the link cannot carry at all (`invalid`) ends it. |
| Q-6 | **Revoke while queued.** The owner revokes the pairing, or the executor does, while commands wait. | The primary drops every queued command of that link when it sees the link `Revoked` or removed (`revoked`), switched off or its queue switch turned off (`changed`), reset to `Pending` or the key blocked, a different `peer_id` or a different pinned key (`relinked`). Checked on every tick and at the second click, so an offline revoke is applied when the link comes back and again before any send. Nothing was on the executor, so there is nothing to sweep there; if a revoke slips past, the executor refuses the fresh send (`revoked`, `notAccepting`, `readOnly`) as in phase 1. |
| Q-7 | **Primary restart.** The queue survives a quit, then fires at login. | The queue is stored with the proposal. On load `AwaitingReconfirm` becomes `QueuedOffline` (a card is re-drawn after a fresh roster, never kept from before the quit), expiry is applied, and any queued command still within its TTL waits for the second click. Nothing is sent on load or on reconnect. With the Chief turned off the queue does nothing: no offer is made, an offer already made is withdrawn, the second click is refused and Send does not queue. |
| Q-8 | **Executor returns with a different roster, key or permission.** The Mono is gone, owns different sessions, has no `canCommand`, or the machine is a different one. | A command leaves `QueuedOffline` only after a **fresh** roster: one answered during the current connection (an in-memory flag of the hub, cleared whenever the link leaves `Connected`; a stored snapshot or one from an earlier connection never counts). Then the app re-runs the same routing as at propose: the same Mono must still be an owner of the session, `canCommand` must be true, the permission must be `control`, and the link's `peer_id` and pinned key must equal the queued ones. Any failure drops the command to a `Refused` reason (`changed`, `readOnly`, `relinked`) and it is not offered for confirmation. Deviation: the session's title, project and branch are not re-read (the roster carries ids only and a status read needs a Chief call); the card shows the values stored at propose time and the executor re-checks the session against its selection on send (`notSelected`, `unknownSession`). The same checks run again at the second click. |
| Q-9 | **Clock skew and clock jumps.** A wrong clock extends or shortens the TTL, or backdates a command. | Queue time and expiry use only the primary's wall clock, read twice on the same machine; the executor's clock is never involved in the TTL. A clock that moved back by more than `QUEUE_SKEW_TOLERANCE_MS` (60 seconds) before `queued_at`, or behind the latest time a queue pass already saw in this run, makes the command `Refused("clock")` (fail closed), so a rollback cannot stretch a deadline. The high-water time is in memory only; after a restart the check against `queued_at` remains. A suspended machine ages normally because the wall clock advances. The executor's own clock window applies to the fresh `createdAt` unchanged. |
| Q-10 | **Queue as a flood or hidden backlog.** | At most `QUEUE_MAX_PER_EXECUTOR` (3) and `QUEUE_MAX_TOTAL` (5) queued commands. A new Send that would exceed the cap is refused with an error on the card, nothing stored and the card stays open. |
| Q-12 | **Owner away when the card turns `AwaitingReconfirm`.** | Nothing happens until a click; there is no notification action. The TTL ends the card. |
| Q-13 | **The executor fakes its roster to trigger an offer.** | It only makes the card ask for a click; the executor still re-checks everything on send. |
| Q-14 | **Chief turned off and on within the TTL.** | Proposals are the Chief's records; the same expiry, link and click rules apply to whatever is loaded. |
| Q-11 | **Only the desktop can confirm.** | The web Send path keeps refusing remote proposals (`needs_desktop`); the second click is only the desktop card button (`ChiefClick::Reconfirm`). No mobile or web method, no `chief.*` action, can queue, promote or reconfirm. A test checks that no `METHODS` or `PEER_METHODS` entry names a queue or reconfirm method, and that the Chief refuses `chief.reconfirm`, `chief.queue` and `peer.command.send`. |

### Flow

1. The Chief proposes as in P3. The card shows Send/Edit/Cancel.
2. Send while the executor is `Offline` or `Connecting`, queueing on for that link, the last roster
   snapshot still showing the same Mono as an owner with `canCommand`, and caps free:
   `AwaitingOwner -> QueuedOffline`, `confirmed_at` stays `None`, `queue` is set, audit
   `peer_command_queued`. The chip reads "Queued, waiting for <machine>" and the card note gives
   the queued time and the expiry time (absolute local times). Send while the link is `Pending`,
   `Revoked`, switched off or has no snapshot is refused as in phase 1. Send while `Connected` is the
   phase 1 path, unchanged.
3. The tick (`peer_queue_tick`) runs expiry and link checks for all queued commands. When the link
   is `Connected` with a fresh roster and the checks of Q-8 pass, and the command is the oldest of
   its session (Q-4): `QueuedOffline -> AwaitingReconfirm`. If the link drops before the click,
   `AwaitingReconfirm -> QueuedOffline`.
4. The second click (`chief_reconfirm`) re-runs expiry, the link and roster checks, the digest and
   visibility check (Q-3), then `AwaitingReconfirm -> QueuedAtPeer` with `confirmed_at = now`,
   audit `peer_command_reconfirmed`, and writes `peer.command.send` with `createdAt = now`. From here
   the phase 1 states apply.
5. Every drop (expiry, revoke, change, clock, cancel) is a terminal state with a reason, shown on the
   card, audited as `peer_queue_dropped` with the reason (`cancelled` for the owner's Cancel), and recorded in `commands.jsonl`.

### Limits and constants

`QUEUE_TTL_MS = 60 * 60_000`, `QUEUE_MAX_PER_EXECUTOR = 3`, `QUEUE_MAX_TOTAL = 5`,
`QUEUE_SKEW_TOLERANCE_MS = 60_000`, `RECONFIRM_MIN_VISIBLE_MS = 1_000`. All in
`mono/peer_queue.rs`; none is user configurable in phase 3.

### Deviations from the spec above

- Mitigation 9 ("offline means refuse, no queue") and the Failure modes row "Executor offline" hold
  only while `queue_offline` is off, which is the default and the only state on upgrade.
- Decision 5 ("no queue in the MVP") is the MVP rule; phase 3 adds this queue, on the primary only.
- Primary quits: phase 1 says open remote proposals stay `awaitingOwner`; a queued one stays
  `QueuedOffline` (never `awaitingOwner`, never sent without the second click).

### Test plan (phase 3)

Core (`mono/peer_queue/tests.rs`, injected `now`): every transition and its refusals; expiry
boundary (exactly at, one before); clock backwards beyond and within the tolerance; FIFO per session
across cancel and expiry; caps; digest changes with each field; `fix_interrupted` turns
`AwaitingReconfirm` into `QueuedOffline`; serde round trip with and without `queue`; old roster loads.
Policy: no `METHODS`, `PEER_METHODS` or Chief allow list entry can queue or reconfirm.
GPUI (`monos/peer_queue_tests.rs`, fake link, fixed clock): Send offline with the switch off is
`refused("offline")`; with it on is `QueuedOffline` and the fake link records **no write**; the
executor returning promotes only after a fresh roster; no write happens on return; the second click
writes once with `createdAt` of the click; a changed digest, a too early click, an expired command, a
changed Mono, a lost `control`, a changed peer id or key, a revoked link and a second click are each
refused with no write; FIFO per session; cancel from both states; offline again before the click
returns to `QueuedOffline`; restart (rebuilt manager) keeps `QueuedOffline` and resets
`AwaitingReconfirm`; the web Send path and `chief_confirm` on a queued card refuse; queue caps.
Web: `stateText` for the two new states.
