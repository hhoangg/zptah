# File transfer between the phone and the desktop

Status: design, not implemented. Scope: the PWA (`web/`), the relay worker
(`web/worker`) and the desktop web link (`crates/monocode-core/src/mobile`).

## Problem

In the PWA on an iPhone, talking to the desktop through the relay, a pasted
screenshot sometimes reaches the agent, but many images fail and large files
cannot be sent at all. Users also want to send files from the phone's Share
button, and to get files the agent produced back onto the phone.

## Why sends fail today (verified)

Attachments travel as base64 inside the `conversation.send` / `session.start`
request (`web/app/src/features/composer/attachments.ts:129`). The request is
Noise-encrypted and split into chunks, so a per-WebSocket-message limit is
**not** the cause:

| Limit | Value | Where |
|---|---|---|
| Relay frame | 65,555 bytes (20 header + 65,535 body) | `web/protocol/src/limits.ts:25` |
| Reassembled request | 8 MiB | `web/protocol/src/limits.ts:34` |
| Composer cap shown to the user | 8 MiB of base64 (about 6 MiB raw) | `web/app/src/features/composer/attachments.ts:12` |
| Images sent as picked (no re-encode) | up to 1.5 MiB, longer side up to 2048 px | `attachments.ts:23`, `attachments.ts:18` |
| **Device inbound rate** | **1 MiB/s, bucket capacity 1 MiB**, 40 msg/s, burst 100 | `web/protocol/src/limits.ts:96`, `web/worker/src/relay/bucket.ts:41` |
| Breach handling | frame **silently dropped**; 3 breaches in 10 s close the socket with 4008 | `web/worker/src/relay/DesktopRoom.ts:249-252` |
| Desktop attachment cap | 20 MiB total | `crates/monocode-core/src/composer.rs:10` |

The PWA sends every chunk of a message back to back with no pacing
(`web/app/src/link/session.ts:450`). The byte bucket holds only 1 MiB, so a
request whose encrypted size is over about 1 MiB (an image of roughly 750 KB
before base64) loses frames in the relay. The desktop never completes the
reassembly, the request times out (35 s) or the socket is closed with 4008.
Small re-encoded JPEGs fit, which is why some screenshots work; a PNG
screenshot under 1.5 MiB is sent as is and fails. The advertised 8 MiB is
unreachable.

Even with pacing, the relay is a poor pipe for files: 1 MiB/s at best, every
64 KiB is a billed Durable Object message, the whole file sits base64-encoded
in memory on both sides, and the agent receives the bytes instead of a path.

## Goals

1. Phone → desktop: a file reaches a Mono chat or a session as a **path on the
   Mac** plus metadata; images can still be shown to the model.
2. Desktop/agent → phone: the user can download a result on the phone.
3. Share from the phone: Android Share sheet (PWA `share_target`); iOS waits
   for the native share extension.
4. Files up to 100 MB, with progress, retry and resume.
5. End-to-end encrypted: the relay, the worker and R2 never see plaintext.

Non-goals: syncing folders, sharing between users, an upload path that is not
end-to-end encrypted (an iOS Shortcut was considered and dropped for this
reason).

## Options

| | A. Chunked over the relay | B. Encrypted blobs in R2 (chosen) | C. LAN / WebRTC direct |
|---|---|---|---|
| Works off the home network | yes | yes | LAN no; WebRTC needs TURN for many carriers |
| Throughput | ≤ 1 MiB/s per device (relay quota) | phone uplink, parallel parts | best on LAN |
| Size | bounded by memory and the 60 s reassembly timeout | 100 MB cap (policy, not technical) | unbounded |
| Cost (hosted) | one DO message per 64 KiB, DO CPU and memory | R2 Class A/B ops, short-lived storage; egress free | none, or a TURN bill |
| Resume after a dropped connection | no | yes (multipart parts) | no |
| Self-host | works today | needs an R2 bucket binding; falls back to A | needs STUN/TURN config |
| Complexity | low | medium | high (ICE, iOS background limits) |

Decision: **B**, with A (after the PR 0 fix) as the fallback for small files
and for deployments without R2. C may come later as an optimisation when both
ends are on the same LAN; it is not needed for correctness.

## Design

### Encryption

- The sender generates a random 256-bit key and a random 96-bit nonce prefix
  per file.
- The file is split into 4 MiB parts. Part `i` is encrypted with AES-256-GCM,
  nonce = prefix ‖ `i` (big-endian u32), AAD = `fileId ‖ i ‖ last-flag`. Each
  part is one R2 multipart part, so parts upload in parallel and a failed part
  is retried alone. The last-flag stops truncation; the index stops reordering.
- The key, nonce prefix, plaintext SHA-256, name, MIME type and size travel
  only inside the existing Noise-encrypted link message to the paired desktop.
  The worker sees an opaque `fileId`, a ciphertext size and the owning
  account. It never sees the key or the name.
- WebCrypto (`crypto.subtle`) on the phone, `aes-gcm` + `sha2` in Rust.

### Data flow: phone → desktop

1. PWA: `POST /api/transfers` `{size, parts}` (session cookie auth, device
   must be paired to the target desktop). The worker checks quotas, inserts a
   row in a new D1 table `transfers`, creates an R2 multipart upload under
   `transfers/<accountId>/<fileId>`, and returns presigned part URLs (15 min).
2. PWA encrypts and `PUT`s parts straight to R2, 3 in parallel, with
   progress. On failure it retries the part; after a reload it asks
   `GET /api/transfers/:id` for the parts already uploaded and resumes.
3. PWA: `POST /api/transfers/:id/complete`. The worker completes the
   multipart upload and marks the row `ready`.
4. PWA sends the chat message over the link as today, with
   `files: [{fileId, name, mimeType, size, sha256, key, noncePrefix}]` instead
   of base64 `attachments`.
5. Desktop: gets a presigned GET from the worker (desktop token auth, the
   desktop must own the account of the transfer), streams and decrypts part by
   part to a temp file, checks the SHA-256, moves it into the inbox, then
   `DELETE /api/transfers/:id` (deletes the R2 object, row → `consumed`).
6. Desktop starts the turn with the inbox path attached as a file path
   (`validate_attachments`/`prepare_prompt` in
   `crates/monocode-core/src/composer.rs`), so images are still sent as vision
   input and everything else is a path in the prompt.

If the desktop is offline, the file waits in R2 until the TTL; the PWA
already shows that the desktop is offline and keeps the draft.

### Data flow: desktop → phone (phase 2)

The same API in reverse: the desktop uploads an encrypted file and sends
`{fileId, …, key}` to the phone over the link (a `file.offer` event, or the
result of an agent tool `send_to_phone(path)`). The PWA shows a download chip;
on tap it fetches, decrypts in a worker, and opens the share sheet
(`navigator.share({files})`) or saves via a `blob:` link. The phone deletes the
object after a successful download.

### Where files land on the Mac

- Project or worktree: `<project>/.monoptah/inbox/<yyyy-mm-dd>-<hhmmss>-<safe name>`.
  The repo has no existing convention for an in-project inbox; the closest is
  `.evidence/`, which `codespaces.rs` keeps out of git through `info/exclude`.
  We do the same: on first use append `.monoptah/` to the repo's
  `info/exclude` (via `git rev-parse --git-path info/exclude`, so worktrees
  work). We never edit a tracked `.gitignore`.
- A Mono without a project: `<app data>/inbox/<mono id>/…`.
- Files are owner-only (0600), like `attachment.rs` does for pasted blobs.
- The prompt gets the path, name, MIME type, size and "sent from phone".
- Cleanup: inbox files older than 30 days are removed on app start; the
  Settings page shows the size and has a "Clear" button.

### Android Share

`share_target` in the PWA manifest (`method: POST`, `enctype:
multipart/form-data`). The service worker catches the POST, keeps the files in
IndexedDB, and opens a "Send to…" picker (Mono or session). From there the
normal encrypted upload runs, so it is E2E. iOS Safari does not support Web
Share Target for home-screen apps; iOS share waits for the native share
extension (iOS app on hold). No server-side, non-E2E upload path is added.

## Protocol changes

- `web/protocol`: `FileRef = {fileId, name, mimeType, size, sha256, key, noncePrefix}`;
  `conversation.send` and `session.start` accept `files?: FileRef[]` (at most
  `MAX_ATTACHMENTS`, alongside the existing `attachments`). A new capability
  flag in `environment.describe` (`fileTransfer: 1`) tells the PWA the desktop
  understands `files`; without it the PWA uses inline attachments.
- Phase 2: event `file.offer {FileRef, origin}`.
- Worker HTTP API: `POST /api/transfers`, `GET /api/transfers/:id`,
  `POST /api/transfers/:id/complete`, `GET /api/transfers/:id/download`
  (presigned GET), `DELETE /api/transfers/:id`.
- D1 migration: table `transfers(id, account_id, desktop_id, direction,
  ciphertext_size, parts, status, created_at, expires_at)`. Nothing else in D1
  is altered.

## Limits and lifecycle

- 100 MB per file, 10 files per message, 1 GB pending per account, 20 open
  transfers per account. Self-hosters can change them in the worker config.
- R2 lifecycle rule on prefix `transfers/` only: delete objects after 24 h and
  abort incomplete multipart uploads after 24 h. A cron in `web/worker/src/cron.ts`
  marks expired rows and deletes leftovers. No rule touches other prefixes.
- The desktop rejects a file whose size or SHA-256 does not match.

## Security

- Auth: upload needs the PWA session plus a paired device for the target
  desktop; download needs the desktop token of that desktop (or, phase 2, the
  paired device). Presigned URLs are per part, short-lived, scoped to one key.
- Confidentiality and integrity: AES-GCM per part with the key only in the
  Noise channel. A compromised worker or R2 can delete or withhold files, not
  read or alter them undetected.
- Abuse: quotas above, per-account rate limits through the existing
  `modules/ratelimit`, registrations already need invites. Ciphertext is
  opaque, so content scanning is impossible by design; the size caps and TTL
  bound what can be stored.
- Path safety on the desktop: names are sanitised as in `attachment.rs`; the
  inbox path is built by the desktop, never taken from the message.
- Revoking a device stops new transfers; its pending objects expire.

## Cost (hosted)

A 10 MB photo: 3 parts → about 5 Class A ops (create, 3 parts, complete) and
1–3 Class B ops, plus 24 h of storage at worst. At R2 list prices this is
negligible next to the same file as 160 Durable Object messages over the
relay. Egress from R2 is free.

## Rollout

| PR | Content |
|---|---|
| 0 | Hotfix, independent: PWA paces outgoing relay frames under the device quota (about 900 KB/s), and a dropped or too-large send shows a clear error instead of hanging. Raise the device byte bucket capacity only if the relay can afford it. |
| 1 | Protocol types (`FileRef`, `files`, capability flag) and test vectors. |
| 2 | Worker: D1 migration, R2 binding, transfer API, quotas, lifecycle and cron. Deploy runbook update. |
| 3 | Desktop: download, decrypt, verify, inbox with `info/exclude`, attach as path; capability flag. |
| 4 | PWA: encrypted multipart upload with progress, retry, resume; uses `files` when the desktop advertises it. |
| 5 | Android `share_target` and the "Send to…" picker. |
| 6 | Phase 2: desktop → phone (`file.offer`, agent tool, download UI). |
| later | LAN direct path; native iOS share extension. |

Each PR is usable on its own: without R2 or the capability flag, the PWA keeps
sending inline attachments over the (paced) relay.
