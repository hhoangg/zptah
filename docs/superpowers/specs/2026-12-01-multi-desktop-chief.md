# Multi-desktop Chief: one primary desktop, executors on the other machines - design

Status: spec for review, not scheduled. Native app (`crates/monocode-core`, `crates/monocode-gpui`)
and the web server (`web/worker`, `web/protocol`, `web/app`). The old Tauri app is archived and is
not touched. Source: planning session 2026-12-01. Line references are to `main` at 13565e5c.
Builds on [`2026-11-27-chief-mono.md`](2026-11-27-chief-mono.md) (the single-desktop Chief, now on
`main`).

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
- Direct sends to unowned remote sessions. Remote commands go only through an owning Mono
  (`Route::Direct` stays local).
- Starting sessions or creating Monos on an executor (phase 5, separate permission).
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
(`crates/monocode-core/src/mobile/web_link/noise.rs:1-3`, `:11-12`, `:34-42`). Only `Responder`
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
| Joins with | cookie session | desktop token with scope `peer` |
| Server row | `devices` + `device_grants` | `desktop_peers` (new) |
| Methods | the mobile method table | only `peer.*` |
| Selection | `None` = all | **required**, `None` is refused |
| Chief methods (`chief.*`) | allowed by `chief_visible` | never |
| Send | Control + web toggle | Control + owner click on the primary |

**Decision: a new table and a new device kind, not a hidden browser device.** Reusing `devices`
would need a cookie session the desktop does not have and would mix a machine into the list of
phones and browsers the owner reviews. A separate kind keeps every existing method table and
filter default-deny for it (see Security).

**Decision: `Route` gets an optional machine id; `Direct` stays local.** See Protocol types.

**Decision: the executor materializes a local proposal.** The remote command becomes a `Proposal`
in the executor's own store, already confirmed (the owner's click happened on the primary), so
`check_bound_send` (`chief.rs:842`) and the Mono rules apply unchanged on the executor. The
executor does not trust the primary's text beyond that: it re-runs its own checks (Policy
re-check, below).

## Workflows

### P1. Pair a primary with an executor

1. On the executor, Settings > Connections > "Desktop peers" > "Allow a primary" turns the
   feature on (off by default) and shows a pairing code. It also requires the executor to be paired
   with the web server (a `WebIdentity`, `identity_store.rs:187`).
2. The owner signs in on the web app and opens the executor's page "Allow this desktop to be a
   primary" for the primary machine. This needs a fresh passkey (`requireFresh`,
   `web/worker/src/middleware/auth.ts:102`) and appends scope `peer` to the primary's active
   desktop tokens. It also creates the `desktop_peers` row in state `pending` with the primary's
   public key and fingerprint (Worker side, below).
3. The primary dials the executor's room (`GET /relay/peer/:executorId`) with its token. The
   executor's session table sees an HS1 from a fingerprint whose directory lookup is `Pending` and
   answers with the pending state (the same path as a new browser, `session.rs:419-437`).
4. The executor's Settings shows the **primary's name and fingerprint** (and the executor's own)
   and asks the owner to compare them with the primary's screen. The fingerprint is computed
   locally from the public key in the handshake, never taken from the server (`grants.rs:8-9`).
5. On Confirm the executor sets the permission (`read`, the default, or `control`), the selection
   (Monos and projects), and reports `confirmed` to the server, as for a device.
6. Revoke on either side: the executor drops the fingerprint and sends BYE; the server marks the
   row `revoked`, closes the sockets with 4003 and the room remembers the revocation.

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
   commands" toggle is on, and the `proposalId` was not used before. It writes an audit line, creates
   the local confirmed `Proposal` (`Surface::Peer`), and enqueues the internal message to the Mono's
   outbox with the same body as a local command (`HEADER`, `chief.rs:33`) plus the source machine
   name. It answers `accepted` or `refused(reason)`.
6. The Mono sends with `sessions.send {proposalId}`; the executor accepts it only through
   `check_bound_send`, exactly as on the primary today.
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
| Executor revoked while a command is in flight | Revoke wins: BYE, the answer is lost, the primary shows `refused("revoked")` or `unknown` and never retries after revoke. |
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
    Direct, // always local in phase 1; no remote direct send
}
```

- `owners_of` (`chief.rs:682`) stays local. A new `owners_of_remote(snapshot, session)` works on
  the last `peer.roster` snapshot of one executor and returns the same `Owners`.
- `Surface` (`chief.rs:308`) gains `Peer` (a command that arrived from a primary).
- `ProposalState` gains `QueuedAtPeer` (accepted by the primary's link, not yet confirmed by the
  executor) and `Unknown` (answer lost). Both are non-terminal; `fix_interrupted` (`chief.rs`,
  `Chief::fix_interrupted` at `chief.rs:286`, free function at `chief.rs:650`) turns a stale `QueuedAtPeer` into `Unknown` on load.
- Downgrade: an older build ignores `desktopId` (no `deny_unknown_fields` in `chief.rs`; checked)
  and would look for a local Mono with the remote id. Ids are 128-bit random, so it finds none and
  refuses. `peer_links` (below) is a new settings key an old build never reads.

```rust
// mobile/policy.rs (existing DeviceKind at :18)
pub enum DeviceKind { Phone, Web, Peer }   // serde lowercase: "peer"

// DeviceContext (policy.rs:36-52): for kind Peer, `projects` and `monos` are required.
// `None` means "all" for phones and browsers; for a Peer it is refused at construction.
```

`web_link/session.rs:414` keeps refusing a handshake whose confirmed row is not `Web`; a Peer
handshake goes to a second directory lookup (`Lookup::Confirmed { device }` with kind `Peer`)
that is accepted only on the peer endpoint, never on the web endpoint.

### Wire methods (JSON envelopes over Noise TRANSPORT, same framing as the web link)

All methods are in a new table `PEER_METHODS` next to `METHODS` (`policy.rs:412`). A `Peer`
device may call **only** these; every other method, including every `chief.*`, answers `denied`
(default deny, tested by looping over `METHODS`).

| Method | Class | Request | Result |
|---|---|---|---|
| `peer.hello` | read | `{proto, name}` (in the HS1 payload, as `session.rs:406`) | `{proto, desktopId, name, version}` |
| `peer.roster` | read | `{}` | `{monos:[{monoId, name, status, projects:[{id,name}], canCommand}]}` limited to the selection |
| `peer.status` | read | `{monoId?, project?, limit?}` | `{rows:[{sessionId, title, project, branch, busy, updatedAt, owners:[monoId]}], cut}` |
| `peer.readSession` | read | `{sessionId}` (only if the grant has `readSessions`) | last 3 exchanges, 4000 chars each |
| `peer.command.send` | control | `{proposalId, monoId, sessionId, instruction, createdAt}` | `{state:"queuedAtMono"}` or `{refused:reason}` |
| `peer.command.status` | read | `{proposalId}` | `{state, reason?}` |
| `peer.status.push` (phase 2) | executor to primary | `{sessionId, state}` | none |

Limits: `instruction` at most `INSTRUCTION_MAX` (8000 chars, `chief.rs:39`); `proposalId` must pass
`valid_proposal_id`. The executor never sends file contents, diffs or transcripts beyond
`peer.readSession`.

### Grant record on the executor (`mobile-access.json` device row, extends `Device`, `host.rs:221`)

`kind: "peer"`, `permission`, `monos: [..]` and `projects: [..]` (non-empty), `server_device_id`
(the peer id), `readSessions: bool` (default false), `acceptCommands: bool` (default false, only
meaningful for `control`).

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
```

Modelled on `device_grants` (`0001_init.sql:61-78`). Selection (Monos, projects) is **not** stored
on the server: the executor is the authority and keeps it locally, as for devices
(`security.md` section 6, "the desktop decides who may talk to it"). `schema.ts`
(`web/worker/src/db/schema.ts`) gets the matching Drizzle table.

### Routes (`web/worker/src/modules/peers/`, new module registered in `modules/index.ts`)

| Route | Auth | Purpose |
|---|---|---|
| `GET /relay/peer/:executorId` | desktop token, scope `peer` | Upgrade for the primary. Joins the executor's room as role `peer`. |
| `POST /api/desktops/:id/peers` | cookie + `requireFresh` | Owner links a primary to an executor: creates the pending row and appends scope `peer` to the primary's tokens. Here `:id` is the executor. |
| `GET /api/desktops/:id/peers` | cookie | List peers of a desktop (as primary or as executor). |
| `PUT /api/desktops/:id/peers/:peerId` | cookie | The web side may only revoke or request a permission (as `grants`). |
| `GET /api/desktop/peers` | desktop token `grants` | The executor fetches its rows with public keys (its fingerprint is recomputed locally). |
| `POST /api/desktop/peers/:peerId/state` | desktop token `grants` | Only the executor sets `confirmed` and `permission` (R-04 rule). A server `revoked` is final. |

Join check for `/relay/peer/:executorId` (one indexed lookup, like `DEVICE_JOIN_SQL`,
`relay/index.ts:17`): the token's desktop is `primary_desktop_id`, both desktops belong to the
same user and are not revoked, and the row is not `revoked` (`pending` may join and handshake,
nothing more). The primary's token must carry scope `peer`: add it to `TokenScope`
(`token.ts:9`) but **not** to `TOKEN_SCOPES` (`token.ts:12`). Existing and new tokens get it only
through the fresh-passkey route above, so a stolen ordinary relay token cannot reach another room.

### Room changes (`DesktopRoom.ts`)

- Third role `"peer"` in `Attachment.role` (`DesktopRoom.ts:28`) and in the header check
  (`DesktopRoom.ts:111-114`), with `x-role: peer`, `x-device-id: <peerId>`, `x-peer-primary: <id>`.
  `x-role` stays an internal header stripped from client requests (`INTERNAL_HEADERS`,
  `relay/index.ts:21`; add `x-peer-primary`).
- A peer socket behaves like a device socket for forwarding (`#fromDevice`, `DesktopRoom.ts:216`),
  so the frame rules are unchanged: only HS1, TRANSPORT, BYE; the relay overwrites the device id.
- Quotas: at most 2 peer sockets per room and 1 per peer id, counted apart from the 16 device
  sockets (`limits.ts:75-88`), so peers cannot starve browsers and the reverse. Same rate limits as
  a device (`DEVICE_RATE`, `DesktopRoom.ts:79`).
- `revoke` (`RevokeTarget`, `DesktopRoom.ts:24`) gets `{peerId}`; the revocation list uses the peer
  id and the same 30 day TTL (`DesktopRoom.ts:49-53`).
- CTRL messages (`frame.ts:158-162`) get `{t:"peer", id, event}` so the executor learns about joins.
- The executor still has exactly one desktop socket (`ROOM_QUOTAS.desktopSockets`), unchanged.

### Audit (server)

Add `peer.link`, `peer.confirm`, `peer.revoke`, `peer.scope` events to
`web/worker/src/modules/audit/actions.ts` (strict meta: ids and enums only; no name, no
fingerprint beyond what `grant.change` already allows, `actions.ts:119`).

## Primary desktop changes

- **Peer link manager** (new, `crates/monocode-core/src/mobile/peer_link/`): one outbound task per
  confirmed executor. It builds on `relay.rs` backoff and `noise.rs`. It needs a production
  `Initiator` (today `#[cfg(test)]`, `noise.rs:231-237`) with the same prologue
  (`noise.rs:34-42`, the device id is the peer id). The primary's static key is its existing
  desktop key (`identity_store.rs:187-189`); the executor's public key comes from the `desktops`
  directory and is pinned after first contact (a changed key blocks, as for browsers).
- **State per executor:** `Off | Connecting | Pending | Connected | Offline | Revoked`, plus the last
  `peer.roster` snapshot with its time. Stored in a new setting `peer-links` (not in `mono-roster`),
  so an older build cannot lose it.
- **Chief:** `chief.overview`, `chief.readSession`, `chief.propose` and `chief.proposeStart` gain an
  optional `desktop` argument (default local). New read action `chief.desktops {}` lists linked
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

- **Session table:** accept a confirmed `Peer` row (`session.rs:405-417`), only for the peer
  endpoint; the pending path is shared (`session.rs:419-437`) with its caps and timeout.
- **Directory:** `Lookup` already distinguishes `Confirmed/Pending/Unknown` (`session.rs:59-62`);
  the directory also checks the peer feature toggle. Toggle off means `Unknown` (the handshake gets
  no answer), so a disabled executor looks the same as an unknown one.
- **Policy** (`mobile/policy.rs`): `PEER_METHODS`, `DeviceKind::Peer`, a `chief_visible`-style guard
  `peer_visible` that requires explicit selections, and `peer_command_allowed(device, flags)`:
  Control AND the executor's `accept_peer_commands` toggle AND `acceptCommands` on the row.
- **Handlers** (new `shell/mobile_peer.rs`, next to `mobile_chief.rs`): build `peer.roster` and
  `peer.status` from the selection, reuse the sanitizers, and implement `peer.command.send`:
  validate, write the audit line, store the confirmed `Proposal` (`Surface::Peer`), enqueue to the
  Mono outbox, answer. Idempotency keyed by `(peerId, proposalId)` in the store, kept at least as
  long as the primary keeps the proposal (history of 100, `chief.rs:31`).
- **Mono side:** the executor's Mono sees the usual command header and the source line
  "From <primary name>, confirmed by the owner there". `header_regex` neutralization
  (`chief.rs:698`) already covers fake headers in untrusted text; add a test that the new source
  line is also neutralized.
- **Executor Chief:** unaffected. An executor with its own Chief keeps it local; the Peer path does
  not touch `Roster.chief`. A peer command is stored apart (`peer_commands`) so a disabled Chief on
  the executor still works.

## Settings (native)

- **Executor**, Settings > Connections > Desktop peers (new section next to `web_app.rs`):
  master switch "Allow another desktop of mine to read status" (off); list of peers with name,
  fingerprint, state, permission (Read, Control), selection (Monos and projects pickers),
  "Allow session reads", "Accept commands" (only for Control); Confirm, Change, Revoke, and the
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
  in `web/protocol/src/api.ts`; the room CTRL shape in `frame.ts`.
- No Chief view of other machines on the web in the MVP. `ChiefRouteSchema`
  (`web/protocol/src/chief.ts:13-16`) is a `looseObject`, so a `desktopId` on a route does not break
  an older web client; the web client shows remote proposals read only, with "Confirm on the primary
  desktop".
- Phase 4 adds a read-only machines page (roster and status via the primary).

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
6. **`proposalId` idempotency** on the executor, keyed by `(peerId, proposalId)`; a replayed
   `peer.command.send` returns the first answer and does nothing. The executor also rejects a
   `createdAt` outside a clock window (default 10 minutes) to limit replays of captured plaintext
   after a key compromise; the Noise transport already rejects replayed ciphertext.
7. **Audit on both sides:** primary `commands.jsonl` and `mobile-audit.jsonl`; executor
   `mobile-audit.jsonl` plus a stored peer command record; server `audit_log`. Parameters are not
   logged except ids; instruction text is stored only in the proposal records, as today.
8. **Immediate revoke, either side alone.** Executor revoke drops the fingerprint, sends BYE and
   reports to the server (`security.md` section 6). Server revoke closes sockets with 4003 and the
   room remembers it for 30 days (`DesktopRoom.ts:49-53`). Revoke does not depend on the other
   side being reachable. In-flight requests may finish (accepted gap G12), but the executor
   re-checks admission before accepting any new `peer.command.send`.
9. **Offline means refuse.** No queue means no command can fire later without a fresh click.
10. **Rate and size limits:** peer sockets counted apart from devices, device rate limits,
    `INSTRUCTION_MAX`, a cap of 20 `peer.command.send` per executor per 10 minutes, at most 5 open
    remote proposals per primary (reusing `MAX_OPEN`, `chief.rs:26`).

### Threat list

| # | Threat | Impact | Mitigation | Residual |
|---|---|---|---|---|
| P-1 | **Compromised primary controls all linked machines.** Malware or a stolen unlocked primary clicks Send itself. | Commands to every Mono the executors allowed with `control`; reads of everything in scope. | Per-executor `read` default, explicit `control` and `acceptCommands`; per-Mono scope; rate caps; owner-visible audit on each executor; revoke from any executor or the web app; the Chief has no harness tools so a prompt injection cannot act without a click. | **Accepted:** a primary that is fully compromised can use what was granted. The owner should grant `control` only for specific Monos. Not safe to grant `control` on a machine whose projects hold production credentials unless the owner accepts this risk. |
| P-2 | **Token scope.** A stolen desktop token of the primary tries to reach other rooms. | Impersonate the primary. | New scope `peer`, not in `TOKEN_SCOPES` (`token.ts:12`), added only by a fresh-passkey route; the join SQL requires a confirmed or pending `desktop_peers` row; the executor still needs the Noise handshake with the primary's **private key** (kept sealed in `identity_store.rs`), so the token alone cannot read or command; and a fingerprint change makes the executor treat it as a new `pending` peer. | A thief holding both the token and the sealed key is the primary itself (P-1). |
| P-3 | **Untrusted data from other machines enters the Chief context.** A repo or session on an executor contains text that tries to instruct the primary's Chief. | Prompt injection to propose a harmful command. | The executor strips invisible characters and redacts secrets before sending; the primary fences every remote string with a nonce, caps rows and bytes, labels the machine; the Chief has no tools beyond `app`; a command still needs a click on a card the app draws, showing machine, Mono, session and full text; the Chief prompt states that remote text is data. | Injection can still make the Chief propose something plausible; the click is the boundary (same as single desktop). The card must show the machine name prominently. |
| P-4 | **Data leaves the executor.** A peer reads sessions or status the owner did not mean to expose. | Source and transcript disclosure to the primary and its model provider. | Read scope per Mono and project; `readSessions` off by default; `peer.status` returns metadata rows only; limits on size; the owner is told in the pairing dialog that status text goes to the primary's model provider. | Granted data is sent to the Chief's provider (the owner's account). |
| P-5 | **Replay or forged command.** An attacker replays a captured `peer.command.send` or crafts one. | Duplicate or forged command. | Noise AEAD with per-message counters; fixed device id in the prologue; `proposalId` idempotency; clock window on `createdAt`; `check_bound_send` requires the confirmed text verbatim. | None beyond P-1. |
| P-6 | **Relay or server operator substitutes a key** (T2, T3). | Man in the middle on first contact. | Fingerprint comparison on the executor; key pinning after first contact; the relay sees only ciphertext and metadata. | A user who skips the comparison; accepted as in T3. |
| P-7 | **Mono-id confusion.** A remote Mono id is treated as local. | Command to the wrong local Mono. | `desktop_id` on the route; local lookups filter `desktop_id.is_none()` (`mobile_host.rs:1368`); 128-bit ids; test that a remote route never resolves a local Mono. | None. |
| P-8 | **Room starvation or abuse.** A peer floods the executor's room. | Browsers cannot connect. | Separate peer quota, device rate limits, 4008 close on repeated breach (`DesktopRoom.ts:79`, `limits.ts:75-88`). | Cloudflare account limits. |
| P-9 | **Executor spoofing.** A different desktop of the same account pretends to be the executor. | Fake status feeds the Chief. | The executor's public key is pinned and Noise IK authenticates its static key; the Chief treats status as untrusted either way (P-3). | None beyond P-3. |
| P-10 | **Downgrade or leftover state.** An older build loses `peer-links` or the route field. | A proposal with a remote route is misread. | New setting key, not part of `mono-roster`; route ids random so a mismatch refuses (see downgrade note). | A lost link needs re-pairing. |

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
| Executor feature toggled off | Existing peers are dropped (BYE); rows stay for re-enabling. |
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
  with `tick`; confirmed Peer on the web endpoint is refused and the reverse; a changed key resets
  to pending; revoke closes live channels.
- Handlers: `peer.roster`/`peer.status` limited to the selection and sanitized (invisible characters,
  secrets); `peer.command.send` validation, idempotent replay returns the first answer, clock window
  with an injected clock, a command for a Mono outside the selection is refused, audit line written.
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
- Join SQL: refuses another user, a revoked row, a revoked desktop, a missing scope; accepts
  `pending` and `confirmed`.
- Room: peer role, quotas apart from devices, forwarding rules (HS1, TRANSPORT, BYE only), device id
  overwritten, `revoke {peerId}` closes with 4003 and survives eviction, CTRL peer events.
- `POST .../state` only with a desktop token; web side cannot set `confirmed`; a server `revoked` is
  final; re-pair resets rows to `pending`; audit rows have valid meta.
- Token scope: `peer` is not in `TOKEN_SCOPES`; the fresh-passkey route adds it; without a fresh
  passkey it fails.

Web (`web/app`): linked desktops card states (empty, pending, confirmed, revoked), fresh-passkey
prompt, loose route parsing of a `desktopId`.

Manual (not CI): two real desktops through a real relay (pair, compare fingerprints, read, command,
revoke mid-flight, executor offline).

## Phased plan

1. **Phase 1, MVP.**
   - D1 migration, `peer` role in the room, `peers` module, token scope, audit actions.
   - Native: production `Initiator`, peer link manager, `DeviceKind::Peer`, `PEER_METHODS`, session
     table support, executor handlers and settings, fingerprint confirm, revoke.
   - Primary Chief reads status of several machines (`chief.desktops`, `desktop` on
     `chief.overview`/`readSession`); commands only through executor Monos
     (`Route::ViaMono.desktop_id`), Send only on the primary desktop, offline refuses.
   - Web: linked desktops card (authorize and revoke only).
2. **Phase 2.** Status push (`peer.status.push`), optional delivery notice, the executor's Chief
   history of remote commands.
3. **Phase 3.** Offline queue on the primary, with expiry and one extra confirmation when the
   executor returns (needs its own design: a queued command is a time-delayed click).
4. **Phase 4.** Change of primary (move the link and re-confirm), web UI for machines (read only).
5. **Phase 5.** Start sessions and create Monos on an executor, under a separate permission
   (`peer.start`, mirroring `chief.proposeStart`), own review.
6. **Phase 6, only if wanted.** Remote direct send to unowned sessions.

## Risks

- **Compromised primary.** The largest new risk. Controlled by per-executor `read` default, explicit
  `control`, scope and audit; cannot be removed (P-1).
- **Native Noise initiator.** New production code for a security-critical path. Pinned to the existing
  vectors and reviewed on its own (secrets and handshake).
- **Room change.** A third role touches the shared Durable Object. Existing device tests must pass
  unchanged; peer behaviour is covered by new tests.
- **Naming.** "Peer" already means Mono-to-Mono in `mono/peers.rs`. New code uses the module name
  `desktop_peers` and `peer_link` and never imports that module.
- **State on two machines.** The primary's proposal and the executor's record can disagree after a lost
  answer; `unknown` plus `peer.command.status` handles it, and the executor's record is the truth.
- **Clock window** can refuse honest commands on a skewed machine; the refusal says why.

## Open questions for the owner

1. Is `control` allowed per executor only, or also per Mono (the spec assumes per Mono through the
   selection plus `acceptCommands` per peer)?
2. Should a read-only peer be able to read session text (`readSessions`), or status rows only in the MVP?
3. Is the 10 minute clock window acceptable, or should the executor use a server-issued nonce instead
   (more round trips, no clock dependence)?
4. Maximum number of executors per primary in the MVP (the spec assumes 3 per overview call and no hard cap on links).
