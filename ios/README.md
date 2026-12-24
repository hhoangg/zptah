# zptah for iOS

A native iPhone app for zptah. It uses the **same path as the web app (PWA)**: the account's passkey, a device
key registered with the Worker, a grant the desktop confirms ("Confirm this device"), and a Noise IK link over
the Worker's relay WebSocket (`/relay/device/:desktopId`). It adds no new route, permission or remote access.

```
ios/
  core/          Rust crate zptah-ios-core: the link (Noise IK, frames, chunking, rekey, requests, watches,
                 reconnects, transcript patches), exposed to Swift with UniFFI. Tested on Linux in CI.
  App/Sources/   the app target (iOS 17+): sign-in, desktops, keychain, notifications, and LinkBackend, which
                 connects the core to the screens.
  UI/            Swift package with the interface: ZptahUI (design system, screens, the Backend protocol),
                 ZptahWire (the desktop's JSON to view models), ZptahSampleData (invented data, Debug only),
                 ZptahGroup (the Foundation-only base the app and its extensions share), ZptahShared (notifications and Live
                 Activities over ZptahUI).
  Share/         the share extension: share text, links, images and files into zptah
  Widgets/       the widget extension: home and lock screen widgets
  SampleApp/     ZptahSample: the same screens with sample data, for the simulator. Never part of the released app.
  NotificationContent/  the held notification (content extension); Widgets/ also draws the Live Activity
  SampleUITests/ taps through the sample app: tabs, scrolling, keyboard, sending, back
  project.yml    XcodeGen project (the .xcodeproj is generated, not committed).
  scripts/       build-rust.sh, build-ipa.sh, test-core.sh, test-live.sh, test-swift.sh, test-app.sh, test-ui.sh,
                 screenshots.sh, build-icons.mjs
  AppTests/      tests of the app target itself with a link and a server the tests control, run by test-app.sh
  Tests/         Swift tests of the app's pure logic, run by test-swift.sh: watch routing, cookie origin, the order of
                 events when a computer is opened or left, the rules for the device key and the pins, account data,
                 command ids, joining earlier turns, mapping of real samples
```

## Architecture

| Piece | Where | Same as the PWA |
|---|---|---|
| Frames `version,type,channel,deviceId,body` | `core/src/frame.rs` | `web/protocol/src/frame.ts`, checked against `web/protocol/vectors.json` |
| MSG / CHUNK / REKEY plaintexts, 8 MiB reassembly | `core/src/plaintext.rs` | `chunk.ts`, same vectors |
| Noise_IK_25519_ChaChaPoly_SHA256 initiator, prologue `monoptah-web/1‖desktopId‖deviceId‖channel` | `core/src/noise.rs` (on `snow`, like the desktop) | `link/noise.ts`, checked against the published Noise IK vectors in `web/app/src/link/fixtures/` |
| Rekey every 2^16 messages or 1 hour | `core/src/channel.rs` | `secure-channel.ts` |
| Handshake, `state`, requests, watches, presence, BYE | `core/src/session.rs` (pure, no I/O) | `link/session.ts` |
| Relay socket, `ping` every 30 s, reconnect by close code | `core/src/client.rs` | `link/relay.ts`, `close[]` of vectors.json |
| Methods the app may send | `core/src/methods.rs` | a subset of `web/protocol/methods.json` (read/control/param only) |
| Transcript patches (`append`/`remove`/`value`, UTF-16 offsets) | `core/src/transcript.rs` | `app/src/data/watchUpdates.ts` |
| Worker API, cookie session, `Origin` + `X-Monoptah-CSRF` | `App/Sources/WorkerAPI.swift` | `fetch` calls of the PWA |
| Device key (X25519) | Keychain, this device only | IndexedDB, non-extractable |
| Desktop key pin (trust on first use) | Keychain + `check_desktop_pin` | `link/pins.ts` |

Swift gets JSON strings from Rust and decodes only what it renders, so unknown fields from a newer desktop are
kept, like the PWA's loose schemas.

## Interface and sample data

The screens read `AppStore` and `ChatStore` and act through the `Backend` protocol (`UI/Sources/ZptahUI/Model/Backend.swift`).
`LinkBackend` implements it over the link, `SampleBackend` with invented data, so both run the same view code. The
package does not depend on the Rust core, so a view cannot reach it. What the phone may answer is decided only in
`ApprovalPolicy`.

Sample data cannot reach a released app: the `Zptah` target does not link `ZptahSampleData`, and its source is a compile
error outside Debug. The sample app has its own name and bundle id and shows a "SAMPLE DATA" tag.

iOS 17 is the minimum because of `@Observable` (a streaming chat redraws one view, not all of them), scroll anchors and
configurable widgets. The floating glass is the design's own (tint, edge and shadow over a system blur), so it does not
need iOS 26 and looks the same on every version; Reduce Transparency makes it solid.

The icons are Hugeicons (MIT, `UI/Sources/ZptahUI/Resources/Hugeicons-LICENSE.txt`), written by `scripts/build-icons.mjs`.

```bash
xcodebuild -downloadPlatform iOS                        # once: the simulator runtime
ios/scripts/test-ui.sh                                  # unit tests of ios/UI, and taps through the sample app
ios/scripts/screenshots.sh --design DIR --out DIR       # screenshots, each next to its Figma export S01.png, ...
```

Both make one simulator (`zptah-iPhone`), shut it down when done, and build into `ZPTAH_IOS_BUILD_DIR` (default
`ios/.local/build`).

## Build (Mac)

Needs Xcode, `xcodegen` (`brew install xcodegen`) and Rust with `rustup target add aarch64-apple-ios`.
Run one build at a time (the scripts refuse while cargo, rustc or xcodebuild runs).

```bash
ios/scripts/build-rust.sh          # Rust static library -> ios/build/ZptahCore.xcframework + Swift bindings
ios/scripts/build-ipa.sh           # both steps, then an unsigned ios/dist/Zptah.ipa (+ Zptah-ipa.zip)
ios/scripts/build-rust.sh --sim    # also the simulator slice (rustup target add aarch64-apple-ios-sim)
```

To work in Xcode: `ios/scripts/build-rust.sh && (cd ios && xcodegen generate) && open ios/Zptah.xcodeproj`.

Swift tests of the app's pure logic, on a Mac without a simulator: `ios/scripts/test-swift.sh`.
Tests of `AppModel`, `LinkBackend` and `ChatModel` in the simulator, without an account or a network:
`ios/scripts/build-rust.sh --sim && ios/scripts/test-app.sh`.
Linux checks of the core (what CI runs): `ios/scripts/test-core.sh` (fmt, clippy `-D warnings`, tests).

### Against a real relay and a real desktop

`ios/scripts/test-live.sh` runs the core against a Worker started with `wrangler dev --local` and two real desktops:
the scripted `web_link_headless`, then the zptah app itself without a display. It covers pairing, the handshake,
reads, live chats, approvals, questions, reconnects, a command sent again after its answer was lost, and lost access
(revoked, forgotten, signed out), and prints PASS or FAIL per case. With the zptah app it also covers files, changes
and Git (against a bare repository made for the run), the vault (made-up values only), Monos, the Chief, sessions and
the reads of the cloud, and that a read-only device is refused their writes (`scripts/live/pages.mjs`). Nothing
billable is called. The account is
a throwaway one with a software passkey, and `scripts/live/fake-claude.mjs` stands in for the agent, so no model is
called. It talks to localhost only and deletes its temp folder at the end.

It runs on Linux, in a sandbox (see `docs/native/sandbox-build-box.md`), with the packages the native app needs, Node
22.12 or later and pnpm:

```bash
ios/scripts/test-live.sh                          # builds the desktop (long the first time), then runs every case
LIVE_SKIP_BUILD=1 ios/scripts/test-live.sh        # the desktop is built already
ios/scripts/test-live.sh --verbose                # also what the phone sees; LIVE_KEEP=1 keeps the temp folder
ios/scripts/test-live.sh --fixtures ios/Tests/WireFixtures/samples   # also saves what the desktop sent
```

The samples get made-up ids, paths and times (`scripts/live/anonymise.mjs`); read them before you commit them.
`test-swift.sh` maps them with `ZptahWire`; commit the ones it reads. Not covered: a payment card of a Mono's browser
(it needs a real browser session; unit tests cover the guard), a linked computer, a pull request (it needs GitHub),
anything of the cloud beyond its reads, `vault.reveal` and `vault.remove` (the app cannot send them), the desktop's own rekey (after 2^16 messages or an hour) and everything of iOS
itself, such as passkeys, the Keychain, and suspending the app.

## Install on an iPhone

The IPA is unsigned. **LiveContainer** (with SideStore inside) signs it with your own free certificate:

1. On the Mac: `ios/scripts/build-ipa.sh`.
2. Get `ios/dist/Zptah.ipa` onto the phone:
   - by cable: copy it into LiveContainer's Documents (for example with `afcclient`), or
   - AirDrop **`Zptah-ipa.zip`**, not the bare `.ipa` (iOS 26 tries to install a bare `.ipa` and fails); it
     lands in Files › Downloads.
3. LiveContainer › **+** › pick `Zptah.ipa`, then open it.

With SideStore alone: SideStore › My Apps › **+** › the IPA. Free signing expires after 7 days: refresh in
SideStore. The app's data (device key, pins) stays on the phone.

## Passkeys: what works with a free Apple ID

iOS lets an app use a passkey for a domain only if that domain's `/.well-known/apple-app-site-association`
lists the app (`webcredentials`), and the app is signed with the **Associated Domains** entitlement. A free
Apple ID (personal team) cannot use Associated Domains, and LiveContainer runs apps under its own signature, so
**the passkey sign-in in this build fails with "Associated Domains is missing"** when installed that way.

Ways forward (each is a separate, reviewed change):

- **Paid Apple Developer Program** (recommended): sign with Associated Domains
  `webcredentials:zptah.app` (the default server, `https://zptah.app`, the Worker's `RP_ID`) and serve
  `apple-app-site-association` from the Worker listing
  `<TeamID>.app.zptah.ios`. Passkey sign-in then works exactly like the PWA, same RP ID.
- **Sign-in handoff from the PWA** (not built, no paid program): the app opens the PWA in
  `ASWebAuthenticationSession`; after a normal passkey sign-in there, the Worker issues a one-time code bound
  to a PKCE challenge, returned through the session's `zptah://` callback, and the app exchanges it for its own
  session cookie. This adds a Worker route, so it gets its own security review.

## Share sheet and widgets

Both extensions reach the app through the app group `group.app.zptah.ios`; the share extension also through the
keychain group `app.zptah.ios.shared`. They run in the simulator. **On a real phone, app groups and extensions need
signing with the paid Apple Developer Program; that has not been tried, so nothing here says they work there.**
`build-ipa.sh` leaves them out of the IPA unless it is given `--extensions`.

**Share** (`Share/`, views in `ZptahUI/Screens/Share`). The app leaves a ticket in the shared keychain (server,
session cookie, device key, the computers whose key is pinned), readable only while the phone is unlocked. The
extension opens its own link beside the app's, on another channel.

- Nothing is sent before the person taps Send, and only to the computer and chat shown.
- "Sent" is said only after the computer confirmed. A lost answer is "not known", and trying again uses the same
  command id, also after the sheet was closed (only a hash of the request is kept).
- Shared content is checked before it is loaded: ten files, about 6 MB a message, large pictures scaled by ImageIO.
  Only `http` and `https` addresses are links, files are taken only from the share sheet, names keep no path, and
  the temporary copies are removed at once.

**Widgets** (`Widgets/`, views in `ZptahUI/Screens/Widgets`, rules in `ZptahGroup/WidgetFace.swift`). The app writes
names, states and times to the app group when it reads a computer: no message text, nothing an approval or a question
says, no secrets. A widget only reads that and opens a page; it never answers.

- What is 15 minutes old says so, and a computer that is away says when it was saved.
- With "Hide while locked" (on at first) lock screen widgets show counts only; iOS redaction hides names too. With
  "Names and text" off no name is written at all.
- The widgets change while the app runs and reads; with no push they cannot learn anything while it is closed.

"Hide while locked" is one setting for widgets and Live Activities. With it on, the Live Activity card on the lock
screen names nothing and shows no question, because iOS redaction does not cover a Live Activity while access when
locked is allowed. Notifications do not read it: iOS "Show Previews" decides whether their text shows on the lock
screen. "Names and text" off also keeps names out of Live Activities, and both switches survive a sign-out. "Show
running sessions" off ends the Live Activities; only turns started on this phone
get one.

Signing out and `clearAccount()` remove the ticket and everything in the app group, and redraw the widgets; the share
sheet then says to sign in.

## Notifications, actions and Live Activities

**There is no push.** A free Apple ID has no Push Notifications capability and nothing sends one, so the app posts
**local** notifications and updates Live Activities only while it runs:

- It reads `workspace.list` every 15 s while connected and alerts when a session or Mono starts waiting for an
  approval or a question, or finishes a turn (`workspace_alerts` in the core). For a request it reads the
  conversation first, so the notification says what a button would answer.
- A push sent later uses the same `userInfo` (key `zptah`, version 1; `UI/Sources/ZptahShared/Notifications/
  NotificationPayload.swift`) and `aps.category`, and lands in the same code. `scripts/push-samples/` has one file
  per kind, with made-up values; a unit test keeps them in step with the app. To try one:
  `xcrun simctl push <device> scripts/push-samples/approval-low.apns` (the sample app, after it may notify; give
  `app.zptah.ios` before the file for the real app).

The buttons, decided in `NotificationRules` and checked again against the computer before anything is sent:

- **Allow once** only for a session request of risk `low` whose whole text is in the alert itself (the held view may
  be missing: the default IPA has no extensions), on a computer this phone may answer.
  No risk or an unknown one counts as high. Payments, bank, wallet and vault steps and a Mono's browser cards are
  Deny only. Signed out or read only, there is no button that answers.
- Every button that sends needs the phone unlocked. It answers that request id on that computer, once. "Done" is said
  only after a definite answer; an unknown outcome is said as unknown, and nothing is retried on its own.
- A single question offers its choices and, where it allows one, a typed answer. One that cannot be carried whole
  (too long, more than six choices) offers only Open. A finished session takes a reply.
- Each decision has its own command id; only "Try again" repeats one. A button opens its own link beside the app's,
  at most two at once.
- A computer that forgot or revoked this phone leaves the widgets, the share sheet, Live Activities and the lock
  screen. The phone learns it when it next connects to that computer.

The **content extension** (`NotificationContent/`) only draws the held notification; it has no key and no link. A
button is forwarded to the app, which answers with the core. The **widget extension** draws the Live Activity of a
turn started from this phone; it only shows and opens the app. It goes stale when the app is suspended, and it never
says "failed" by itself (the computer reports no such status). Sign out removes delivered and pending notifications,
Live Activities and the shared flags.

**Keep running in background** (Settings, off by default) asks for location access and runs low-accuracy (3 km)
background location with `pausesLocationUpdatesAutomatically = false`, **only** so iOS keeps the app and its relay
connection alive. The location is ignored: never read, stored or sent. It costs noticeable battery and shows the
location indicator.

Deep links `zptah://session/<id>`, `zptah://mono/<id>` and `zptah://open/...` (Live Activity) open a chat.

The screens of iOS itself are tested by `NotificationScreenTests` in `SampleUITests/`, which is slow and skipped
unless asked for: `TEST_RUNNER_ZPTAH_NOTIFICATIONS=1` (and `TEST_RUNNER_ZPTAH_SHOTS=<folder>` for pictures) with
`-only-testing:ZptahSampleUITests/NotificationScreenTests`.

## What needs the paid Apple Developer Program later

- Associated Domains → passkey sign-in in the app itself.
- Push Notifications (APNs) → alerts and Live Activity updates while the app is not running, without the location
  keepalive. It also needs a sender on the server and events from the desktop; neither exists.
- App groups → the share extension and the widgets on a real phone.
- Signing that lasts a year instead of 7 days, TestFlight distribution.

## Security notes

- The session cookie and the device private key are in the Keychain
  (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`), never in `HTTPCookieStorage`, logs or backups.
- The device private key stays in memory while connected: `client::Config` keeps it in `Zeroizing` memory for
  the whole lifetime of the `LinkClient` (reconnects need it) and it is zeroed when the client is dropped. The
  Swift side reads it from the Keychain as `Data` to start the link; Swift does not zero that copy.
- The session cookie is stored with the origin that issued it and only sent back to that origin, so changing
  the server address never sends the old session anywhere else; the app signs out of the old server first.
  The Rust core only uses the cookie for the relay upgrade's `Cookie` header.
- Everything kept for the account goes when the user signs out, when the server ends the session, and when another user
  signs in: `AppModel.clearAccount()` is the one place. It is bound to the user id of `/api/me`. A part that keeps
  something of the account (vault, widgets, the shared container of an extension) registers how to remove it with
  `accountData.onClear("name") { ... }`; the cleaner must work without a link, without a session and at once. The
  device key and the pins are not account data and stay, or signing out would get around the changed-key check.
- A phone that lost its access (409 on the grant) or that the account forgot (403 or 404 while the computer is still
  listed) can ask again: it gets a new device key and registers anew. Its pins stay.
- A command that changes something keeps its id while its answer is missing (`CommandIds`), so the user's retry of the
  same call is answered from the desktop's receipts and does not run twice. The app calls it "may have been sent" then.
  Only an HMAC under a key of this run is held for the parameters. Of the vault only `vault.add` keeps one (the desktop
  has a receipt for it since hhoangg/zptah#347); no other `vault.*` call does.
- `cloud.stop` is the exception: every confirmed Stop gets a new id, since a repeated stop is harmless and the old
  answer to it is not. It also drops the ids held for resume, retry and keep running (not for a move, which creates an
  instance), so asking those again afterwards is a new decision.
- A Git action that the desktop answers with `pending` is asked again under the same command id until there is a result.
  A desktop that sends `detached` in `project.git` also resumes a failed commit and push at the push under that id,
  until a stage, sync or pull request succeeds or it says "The commit was already made". An older desktop keeps a
  failure under its id, so a new one is used. With no branch checked out, nothing that pushes is offered.
  Before a push is asked about and again before it is sent, the branch is read; a changed branch, remote or commit count
  is asked about again. A desktop that reports `head` in `project.git` also gets the confirmed branch and commit
  (`expectedBranch`, `expectedHead`) and refuses when either moved; an older one leaves a short gap between the read
  and the push.
- The vault's clearing rules live in `AppStore` and `VaultState`, not in views.
- What is allowed was on screen: a browser card shows its purpose, lines and site next to the buttons, right-to-left text
  cannot reorder a command, and a text longer than the phone shows can only be denied.
- The desktop key is pinned on first use, and a changed key stops the connection. No setting drops a pin: the only way
  past it is **Forget this phone**, which makes the phone a new device (new key, no server id, signed out) that every
  desktop has to confirm again.
- A Keychain read that fails is an error, never "no pin" or "no key", and a pin that cannot be saved is not trusted
  (`App/Sources/PhoneSecrets.swift`).
- Cloud calls that can bill (start, resume, retry, keep running, move) come from one tap that says so, and nothing
  repeats them. The desktop reports no progress while a session moves to the cloud.
- The app never says an instance is stopped, archived or not billing unless the computer reported it after the action.
  Until then it says "requested", reads again (about every 7 s for 150 s) and then says "not known, check again".
- The terminal is in the sample app only: opening one needs a passkey ticket, which the app cannot get.
- The app only sends the methods in `core/src/methods.rs`; the desktop still enforces grants (read vs control),
  so a read-only device sees the composer and the answer buttons disabled and gets `read_only` if it tries.
