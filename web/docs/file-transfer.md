# Phone-to-desktop uploads over encrypted R2

Status: design, not implemented. It extends the encrypted R2 transfer that already ships for
desktop-to-phone opens (`file.prepare`, #180, features.md F-60a, security.md T19 and section 7
"File transfers", deploy-runbook.md "File transfer bucket"). It reuses that transfer's key and
sealing format, bucket, prefix, grant checks and lifecycle. It adds one upload direction, not
a second system.

## Problem

In the PWA on an iPhone, many pasted or picked images fail to send, and large files cannot be
sent at all. Users also want to send files from the phone's Share button. Files go to a Mono
chat or a session, and the agent should receive a path on the Mac, not base64 in its context.

## Why sends fail today (verified)

Attachments travel as base64 inside the `conversation.send` / `session.start` request
(`web/app/src/features/composer/attachments.ts:129`). The request is Noise-encrypted and split
into chunks, so a per-WebSocket-message limit is **not** the cause:

| Limit | Value | Where |
|---|---|---|
| Relay frame | 65,555 bytes (20 header + 65,535 body) | `web/protocol/src/limits.ts:25` |
| Reassembled request | 8 MiB | `web/protocol/src/limits.ts:34` |
| Composer cap shown to the user | 8 MiB of base64 (about 6 MiB raw) | `web/app/src/features/composer/attachments.ts:12` |
| Images sent as picked (no re-encode) | up to 1.5 MiB, longer side up to 2048 px | `attachments.ts:23`, `attachments.ts:18` |
| **Device inbound rate** | **1 MiB/s, bucket capacity 1 MiB**, 40 msg/s, burst 100 | `web/protocol/src/limits.ts:96`, `web/worker/src/relay/bucket.ts:41` |
| Breach handling | frame **silently dropped**; 3 breaches in 10 s close the socket with 4008 | `web/worker/src/relay/DesktopRoom.ts:249-252` |
| Desktop attachment cap | 20 MiB total | `crates/monocode-core/src/composer.rs:10`, `:163` |

The PWA sent every chunk of a message back to back, with no pacing (`web/app/src/link/session.ts:450`).
The byte bucket holds only 1 MiB, so the relay loses frames from any request over about 1 MiB once
encrypted, which is an image of roughly 750 KB before base64. The desktop never completes the
reassembly, and the request either times out (35 s) or the socket is closed with 4008. Small
re-encoded JPEGs fit, which is why some screenshots work. A PNG screenshot **between about 0.75 and
1.5 MiB** is sent as is and fails. The advertised 8 MiB was unreachable.

PR 0 (#326) fixes this with pacing. Even paced, the relay is a poor pipe for files:
- it carries at most about 0.9 MiB/s;
- every 64 KiB is a billed Durable Object message;
- the whole file sits base64-encoded in memory on both ends;
- the agent receives bytes instead of a path.

## What already exists (main)

| Piece | Where | Reused as |
|---|---|---|
| `ObjectKey` (random 256-bit key + 8-byte nonce prefix, key id) | `crates/monocode-core/src/mobile/file_transfer/crypto.rs` | same type and wire fields (`key`, `nonce`, `chunkBytes`) |
| Sealing: 1 MiB plaintext chunks, nonce `prefix(8) ‖ i (u32 BE)` = 96 bits, AAD `"mt1" ‖ i ‖ final flag` | `crypto.rs:28-37`, `web/app/src/features/filePreview/transfer/decrypt.ts` | unchanged; the browser gains `seal`, the desktop already has `open_chunk` (`crypto.rs:141`) |
| Bucket binding `TRANSFERS`, private, Worker-only | `web/wrangler.jsonc:51`, `deploy-runbook.md` | same bucket |
| Prefix `transfers/<desktopId>/`, 1-day lifecycle rule, no cron, no early delete | `web/worker/src/modules/transfers/index.ts` (`objectKey`), runbook | same prefix, same rule |
| Device grant check (confirmed grant, same user, unrevoked, live-link session binding) | `transfers/index.ts` `DEVICE_GRANT_SQL`, `download` | same check for the device's upload routes |
| 64 MiB plaintext cap | `crypto.rs:35` `MAX_PLAINTEXT_BYTES`, mirrored in the Worker | same cap |
| Desktop → phone: open any allowed file, download, cache | `file.prepare`, `web/app/src/features/filePreview/` | phase 2 only fills gaps (below) |

## Options for the upload path

| | A. Chunked over the relay (PR 0) | B. Encrypted object in R2, streamed through the Worker (chosen) | B′. Same, but presigned R2 URLs | C. LAN / WebRTC direct |
|---|---|---|---|---|
| Off the home network | yes | yes | yes | LAN no; WebRTC often needs TURN |
| Throughput | ≤ 0.9 MiB/s | phone uplink | phone uplink | best on LAN |
| Size | 8 MiB request | 64 MiB (existing cap) | 64 MiB | unbounded |
| Resume | no | per multipart part | per part | no |
| New secrets / config | none | none | S3 access key + secret as Worker secrets, bucket CORS, CSP `connect-src` for `<account>.r2.cloudflarestorage.com` | STUN/TURN |
| Fits "only the Worker reads and writes the bucket" | n/a | yes | no | n/a |

Decision: **B**. Parts go through the Worker, the same way `PUT /api/desktop/transfers/:object`
already streams bodies into R2. We are not taking B′. It would break the runbook's private-bucket
model, put an S3 signing secret on the Worker, and need bucket CORS and a CSP change. All of that
is new attack surface, and it buys only the Worker's CPU time on a byte stream it never buffers.
A (after PR 0) remains the fallback: for desktops without the new capability, and for self-hosts
without the `TRANSFERS` binding. C may come later as a same-LAN optimisation.

## Design

### Sealing on the phone

The phone uses exactly the existing format, so the desktop can open the object with the code it
already has:

- `ObjectKey`: random 32-byte key and **8-byte** nonce prefix (`crypto.getRandomValues`). The key id
  is computed as on the desktop.
- Chunk `i`: 1 MiB of plaintext (`CHUNK_BYTES`), nonce `prefix ‖ i` (12 bytes, valid for both
  WebCrypto and `Aes256Gcm`), and AAD `"mt1" ‖ i (u32 BE) ‖ final`. An empty file is one bare tag.
- The phone reads the `File` with `Blob.slice` one chunk at a time, so memory stays bounded.
- It computes the plaintext SHA-256 while sealing, and the desktop checks it.
- The browser gets one new function, `sealChunk`, next to `decrypt.ts`. It shares the format test
  vectors with `crypto.rs`.

### Multipart layout (R2 rule: non-final parts ≥ 5 MiB and all the same size)

GCM chunks and R2 multipart parts are decoupled. One multipart part is **8 sealed chunks**:
`8 × (1 MiB + 16)` = 8,388,736 bytes. Every non-final part has that exact size, the final part
is whatever remains (at least one chunk), and chunk boundaries never straddle a part. A file
of at most 8 MiB (`≤ 8 MiB`, exactly one 8-chunk part) is a single `PUT`, with no multipart. The largest file (64 MiB) is 8 parts.

Resume works part by part: a failed part is sent again on its own, with its chunks sealed again
under the same key and indexes, so it produces the same bytes. The upload id and key live only in
the page's memory. A reload starts over, and the abandoned upload is aborted by the lifecycle
rule (below). Keeping the key in IndexedDB to survive reloads is not worth the exposure.

### Object name

The phone does not hold the desktop's HMAC name secret, so upload objects get a random name:
`<64 hex random>.<16 hex key id>`, which matches the existing `OBJECT_NAME`. Upload objects sit
under their own sub-prefix: `transfers/<desktopId>/up/<object>`. That sub-prefix:
- is still covered by the `transfers/` lifecycle rule;
- can never collide with a desktop-published object;
- lets the desktop routes keep refusing it, since `:object` cannot contain `/`.

A random name reveals nothing about the content, and two uploads of the same file are two objects.

### Data flow: phone → desktop

1. The PWA checks the desktop's capability **`fileUpload`**. This is a new name. `fileTransfer`
   keeps meaning `file.prepare` only (`policy.rs:1301`). Without `fileUpload`, the PWA uses
   inline attachments over the paced relay.
2. Upload, with session cookie auth plus a confirmed **Control** grant of `?device=` for
   `:desktopId`: the query is `DEVICE_GRANT_SQL` from `download` **plus `g.permission = 'control'`**
   (that query alone checks only `g.state = 'confirmed'`, so a read-only device would pass it), with
   the same live-link binding and one 404 for every refusal. PR 2 adds a test that a read-only
   device gets the 404 on every upload route:
   - `POST /api/uploads/:desktopId/:object?device=ID` `{size}` creates the multipart upload and
     returns `{uploadId}`. A file ≤ 8 MiB skips this step and uses a single `PUT` without `part`.
   - `PUT /api/uploads/:desktopId/:object?device=ID&upload=…&part=N` sends one part.
     `Content-Length` must equal the part size the layout dictates.
   - `POST /api/uploads/:desktopId/:object/complete?device=ID&upload=…` completes it. The Worker
     checks the total against `sealedSize(size)`.

   The paths live under `/api/uploads/`, which does not overlap `/api/transfers/:desktopId/:object`
   or `/api/desktop/transfers/:object`. The PWA sends at most 3 parts in parallel and shows
   progress.
3. The PWA sends the chat message over the link:

   ```
   uploads: [{object, name, mimeType, size, hash, key, nonce, chunkBytes}]
   ```

   It goes in `conversation.send` and `session.start`, next to `attachments`, and the total stays
   within `MAX_ATTACHMENTS` (10). The key exists only in this Noise-encrypted message.
4. The desktop fetches the object with a new desktop-token route,
   `GET /api/desktop/uploads/:object` (scope `relay`). The R2 key is
   `transfers/<authenticated desktopId>/up/<object>`, so a desktop reads only its own uploads.
   - It streams and opens chunk by chunk (`ObjectKey::from_parts` + `open_chunk`) into a temp file.
   - It checks size and SHA-256 and refuses on mismatch.
   - It moves the file into the inbox.
5. Nothing deletes the object early. The existing 1-day rule removes it. This keeps the runbook
   decision ("no cron and no early delete"), and the object is ciphertext under a key that only
   existed in the Noise channel and the desktop's memory. (An early `DELETE` by the desktop would
   save a day of storage. That is not worth a new destructive route or a change to the documented
   decision.)
6. The desktop starts the turn (next section).

If the desktop is offline, the send fails as today: the message needs the link. The object
expires unused.

### How the agent sees the files

- **Non-images go in as a plain path**, never through `validate_attachments`. The prompt gets a
  line per file:

  ```
  Files from phone: <path> (<name>, <mimeType>, <size>)
  ```

  The 20 MiB `MAX_EMBED_BYTES` therefore does not apply to them, and the 64 MiB cap is the only
  one.
- **Images** of a vision type (`image_mime`: png, jpeg, gif, webp) are also attached as vision
  input through `validate_attachments` / `prepare_prompt`, in order, while the running total stays
  ≤ 20 MiB. Any image past that total, or of another type (heic, tiff), goes in as a path only.
  The PWA keeps re-encoding photos to 2048 px JPEG, so in practice every image is attached.
- Where files land:
  - in a project or worktree: `<root>/.zptah/inbox/<yyyy-mm-dd>-<hhmmss>-<safe name>`. The
    folder is named for zptah, the fork's user-facing identity. It does not share a folder with
    Monoptah, and nothing in the repo uses `.monoptah/` in projects today. On first use the
    desktop appends `.zptah/` to the repo's `info/exclude`
    (`git rev-parse --git-path info/exclude`, which works in worktrees), the same way
    `codespaces.rs` keeps `.evidence/` out of git. It never edits a tracked `.gitignore`;
  - in a Mono without a project: `<app data>/inbox/<mono id>/…`.
- Files are written owner-only (0600). Names are cleaned as in `attachment.rs`, and the path is
  always built by the desktop.
- Inbox files older than 30 days are removed on app start, and Settings shows the size with a
  Clear button.

### Desktop → phone (phase 2: gaps only)

Opening, previewing and downloading any allowed desktop file on the phone already works through
`file.prepare` (F-60a), and an agent reply that names a path shows a chip that opens it. What is
missing:

1. **Share sheet.** A "Share" action next to Download calls `navigator.share({files})` with the
   decrypted bytes. On iOS this is the only way to put a file into Photos or Files from a PWA.
2. **A file card the agent can post.** An explicit "sent to your phone" card for a path. It is
   rendered from a path in the turn, so it needs no new transfer: the card opens through
   `file.prepare`. A push notification can point at it.
3. **Files over 64 MiB** stay out of scope in both directions.

### Android share

`share_target` goes in `public/manifest.webmanifest`, with `method: POST` and
`enctype: multipart/form-data`. The service worker:
1. catches the POST;
2. keeps the files in IndexedDB until the next step and deletes them after;
3. opens a "Send to…" picker (Mono or session).

The normal sealed upload then runs, so the path is end-to-end encrypted. iOS Safari does not
support Web Share Target for home-screen apps. Share on iOS waits for the native share extension.
No upload path that is not end-to-end encrypted is added (an iOS Shortcut was considered and
dropped).

## Protocol changes

- `web/protocol`:
  - an `Upload` type, the same fields as the `file.prepare` answer minus `reused`, plus `name`
    and `mimeType`;
  - `uploads?: Upload[]` on `conversation.send` and `session.start`;
  - the capability string `fileUpload`;
  - `methods.json` and the mock desktop (`mock-desktop/test/params.ts`) are updated.
- Worker routes:
  - device: `POST`/`PUT /api/uploads/:desktopId/:object` and `…/complete`;
  - desktop: `GET /api/desktop/uploads/:object`.

  Like the existing transfer routes, they stay outside the JSON route registry because their
  bodies are binary.
- Desktop: `file_transfer::receive` (fetch, open, verify, place), and the `fileUpload`
  capability, which is advertised when the link is paired with a Worker that has `TRANSFERS`.
- **No D1 table, no cron.** Quotas use the existing `modules/ratelimit`, and cleanup is the
  lifecycle rule.

## Limits and lifecycle

| Item | Limit |
|---|---|
| Per file | 64 MiB plaintext (the existing `MAX_PLAINTEXT_BYTES`; an earlier draft said 100 MB, dropped to keep one cap and one Worker check) |
| Per message | 10 files |
| Upload rate | 256 MiB of new upload bytes per device per 10 minutes, and 30 upload creations per device per 10 minutes, in `modules/ratelimit` |

These bound the bucket the way the desktop's 64 MiB / 10 min window does for `file.prepare`.

The runbook's lifecycle command gains `--abort-multipart-days 1`. This is bucket configuration
(R2 lifecycle rules can abort incomplete multipart uploads; PR 2 checks the flag against the wrangler version in use), not a cron, and it removes
uploads a reload abandoned. The rule otherwise stays "expire `transfers/` after 1 day", and the
`up/` objects inherit it.

## Security (to extend T19 and section 7 in `security.md`)

Proposed T19 additions:

- **Who can write.** Only a session of the owner with a confirmed, unrevoked **Control** grant of
  the named device for the named desktop (and the session that holds that device's live link) may
  create or write `transfers/<desktopId>/up/*`. A read-only device cannot upload. One 404 for
  every refusal.
- **Who can read.** Only that desktop's token may read `up/*` of its own prefix. No device route
  reads `up/`. The existing desktop `HEAD`/`PUT` routes never reach `up/`, because `/` is not
  allowed in `:object`.
- **Confidentiality and integrity.** The phone seals with the existing format, and the key travels
  only in the Noise channel. A compromised Worker or R2 can withhold or delete an upload. It
  cannot read one, and it cannot alter one without the desktop's tag or SHA-256 check refusing it.
- **Abuse.** The rate limits above, invite-only accounts, the 64 MiB cap, and the 1-day
  expiry. Ciphertext cannot be scanned, by design.
- **On the desktop.** The inbox path is built by the desktop. Names are cleaned, files are
  owner-only, and nothing is executed or opened automatically. Every received file is one line in
  `mobile-audit.jsonl` with the method, device, size, target folder and the refusing rule if any.
  The audit line never holds content, the key or the object name.
- **What stays visible to Cloudflare.** Object size, timing, the desktop id in the prefix, and the
  device id in the URL. This is the same as for `file.prepare` today.

## Cost (hosted)

A 20 MiB upload is a create, 3 parts and a complete, which is 5 Class A operations. The desktop
fetch is 1 Class B. Add at most two days of storage until the rule runs. Worker requests carry
the bytes, but R2 egress is free. The same file over the relay would cost about 320 Durable
Object messages and 20+ seconds of a paced socket.

## Rollout

| PR | Content |
|---|---|
| 0 (#326) | Relay pacing in the PWA under the device quota, which also holds frames while `WebSocket.bufferedAmount` > 256 KiB. The timeout grows with the queued bytes, and there is a clear error when a large send still times out. |
| 1 | Protocol: `Upload`, `uploads`, `fileUpload`; `sealChunk` in the browser with shared vectors against `crypto.rs`; T19 and section 7 updated in `security.md`. |
| 2 | Worker: `/api/uploads/*` and `/api/desktop/uploads/:object`, the grant check with `g.permission = 'control'` and a read-only-device test, the part-size rule, rate limits. The runbook gains `--abort-multipart-days 1`. |
| 3 | Desktop: `receive`, the `.zptah/inbox` with `info/exclude`, the path/image rule in the prompt, audit, the `fileUpload` capability. |
| 4 | PWA: sealed upload with parts, progress and retry; it sends `uploads` when the desktop advertises `fileUpload`. |
| 5 | Android `share_target` and the "Send to…" picker. |
| 6 | Phase 2 gaps: Share action, agent file card. |
| later | LAN direct path; native iOS share extension. |

Each PR is usable on its own. Without `fileUpload` or the binding, the PWA keeps sending inline
attachments over the paced relay.
