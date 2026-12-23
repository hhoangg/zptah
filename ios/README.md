# zptah for iOS

A native iPhone app for zptah. It uses the **same path as the web app (PWA)**: the account's passkey, a device
key registered with the Worker, a grant the desktop confirms ("Confirm this device"), and a Noise IK link over
the Worker's relay WebSocket (`/relay/device/:desktopId`). It adds no new route, permission or remote access.

```
ios/
  core/          Rust crate zptah-ios-core: the link (Noise IK, frames, chunking, rekey, requests, watches,
                 reconnects, transcript patches), exposed to Swift with UniFFI. Tested on Linux in CI.
  App/Sources/   SwiftUI app (iOS 16+): sign-in, desktops, Monos, sessions, chat, approvals, questions,
                 notifications, settings.
  project.yml    XcodeGen project (the .xcodeproj is generated, not committed).
  scripts/       build-rust.sh, build-ipa.sh, test-core.sh, test-swift.sh
  Tests/         Swift tests of the app's pure logic, run by test-swift.sh: watch routing, cookie origin, the order of
                 events when a computer is opened or left, and the rules for the device key and the pins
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
Linux checks of the core (what CI runs): `ios/scripts/test-core.sh` (fmt, clippy `-D warnings`, tests).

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
- **Sign-in handoff from the PWA** (planned PR 2, no paid program): the app opens the PWA in
  `ASWebAuthenticationSession`; after a normal passkey sign-in there, the Worker issues a one-time code bound
  to a PKCE challenge, returned through the session's `zptah://` callback, and the app exchanges it for its own
  session cookie. This adds a Worker route, so it gets its own security review.

## Notifications without APNs

A free Apple ID has no Push Notifications capability, so the app posts **local** notifications while it runs:

- It polls `workspace.list` every 15 s while connected and alerts when a session or Mono starts waiting for an
  approval or a question, or finishes a turn (`workspace_alerts` in the core).
- Approval alerts have **Open** / **Deny**, never Allow: the desktop sends no risk level, so the phone cannot
  know a request is low risk. Question alerts have a text **Answer** (sent as the custom answer of the first
  question, when it allows one). Deny and Answer need the phone unlocked, and the actions only exist for a
  device the desktop gave Control.
- The in-app card offers **Allow once** only where the desktop leaves it (`approval_can_allow` in the core):
  not for a request the desktop cut or marks `answerable: false`, and not for its browser payment card. That
  card is recognised by its title, because the desktop sends no marker for it and would accept the answer.
- **Keep running in background** (Settings, off by default) asks for location access and runs low-accuracy
  (3 km) background location with `pausesLocationUpdatesAutomatically = false`, **only** so iOS keeps the app
  and its relay connection alive. The location is ignored: never read, stored or sent. It costs noticeable
  battery and shows the location indicator.
- Deep links `zptah://session/<id>` and `zptah://mono/<id>` open a chat (the PWA's Web Push click can hand off
  to the app with them; that PWA change is planned for PR 2).

Later, with the paid program: the categories (`APPROVAL`, `QUESTION`, `FINISHED`), action ids and `userInfo`
keys in `App/Sources/Notifications.swift` are the contract a remote push would use. Adding APNs needs only the
registration (`registerForRemoteNotifications`), a Worker sender next to Web Push, and a Notification Service
Extension; the action handling stays as it is.

## What needs the paid Apple Developer Program later

- Associated Domains → passkey sign-in in the app itself.
- Push Notifications (APNs) → alerts while the app is not running, without the location keepalive.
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
- The desktop key is pinned on first use, and a changed key stops the connection. No setting drops a pin: the only way
  past it is **Forget this phone**, which makes the phone a new device (new key, no server id, signed out) that every
  desktop has to confirm again.
- A Keychain read that fails is an error, never "no pin" or "no key", and a pin that cannot be saved is not trusted
  (`App/Sources/PhoneSecrets.swift`).
- The app only sends the methods in `core/src/methods.rs`; the desktop still enforces grants (read vs control),
  so a read-only device sees the composer and the answer buttons disabled and gets `read_only` if it tries.
