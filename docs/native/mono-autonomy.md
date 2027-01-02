# Mono hard rules and the zptah Vault

What a Mono may do on its own (P2 of
[`docs/design/long-context-memory.md`](../design/long-context-memory.md)). The code is
`crates/monocode-core/src/mono/autonomy.rs` (the rule and the app-action classes, pure data), the gate in
`crates/zptah-monos/src/monos/host.rs` (`app_call_gated`), the browser gate
(`crates/monocode-core/src/mono/browser/ardia/upstream/judge.rs`) and the vault
(`crates/monocode-core/src/mono/vault.rs`).

Every Mono acts on its own and reports. #316 removed the autonomy levels (Observe, Propose, Act), the per-class levels
and the task categories of #290, and every hard rule of the app's actions: merging a pull request, force-pushing,
deleting sessions, cloud workspaces, habits, workflows or Today notes, adding a project, and `sessions.answer`
approving such a prompt no longer ask the owner. A habit run or heartbeat may do whatever the Mono's chat may (habits,
terminals, the checkpoint, app updates, projects, `sessions.answer`, `monos.send`, workflows, cloud moves, dropping
board items, completing, snoozing or dismissing Today tasks); only the read-only nightly check still writes nothing. A
Mono may answer a session's permission prompt for the session (`sessions.answer` with `always:true`). The Mono's
context tells it to ask only about money and about the rules the owner gave it (its soul or memory): any other limit
is the owner's own rule. One hard rule remains, enforced by the browser.

## The hard rule

It holds for every Mono at every browser level, and no setting relaxes it. It is in the Mono's context (`<autonomy>`)
and shown read only on the desktop (Mono settings > Browser > Hard rule) and the PWA (`mono.profile` `hardRules`).

1. **Payments always ask.** In the browser a payment, a card number, an act on a banking or payment site, or sending a
   payment page again (reload, back or forward onto the answer of an order, checkout or payment form) opens an
   approval card, even at Full auto.

Not a rule about what a Mono may do, but a protection of the secrets: **passwords and one-time codes are typed only from
the zptah Vault.** A Mono types into a password or one-time code field only with `browser_fill_secret` (below), so the
value never passes through the Mono. Any other typing into a password, one-time code or recovery code field is refused.
One exception, at the browser's Full auto level only (#365): `browser_fill_emailed_code` types a code a site just emailed
(see "Emailed one-time codes").
A password the user gives in the chat the Mono saves with `vault.add` (with its site) and then types from the vault.

## The zptah Vault

One vault for the whole app; every Mono can use every entry.

- **An entry** has a name (unique, case-insensitive), an optional site and username, a note, and a secret value (a
  password, a one-time code seed or any other secret). The value is sealed with AES-256-GCM under the key every stored
  credential of the native store uses (`credentials.key` next to the database, `accounts::sealed`), bound to the entry
  id; nothing is macOS-only. Table `vault_entries` in the native store database.
- **Monos use values without seeing them.** `app vault.list` answers names, sites, usernames, notes and times only.
  The browser tool `browser_fill_secret {ref, entry}` reads the value inside the app and types it into the field like
  `browser_fill` (same gate, same payment rule); the value is taken out of the answer, the browser trail keeps only a
  summary with the entry name, and an error that quotes it is scrubbed. It is typed only into a password or one-time
  code field whose kind zptah could read. On the entry's own site (a full origin matches exactly; a bare site matches it
  and its subdomains over https) it is typed at once; on any other site, or for an entry with no site, the owner is
  asked first (the card is credential entry: never granted, asked at every level, answered on the computer only). The value goes to Ardia on
  stdin (`ardia browse ... batch --bail`, one JSON line), never as a command-line argument. Once a value was typed in a
  browser conversation, every later tool result of that conversation is scrubbed of it (a snapshot shows
  `[vault value]`) and `browser_screenshot` is refused there. A site must be an http(s) origin (no path, query,
  credentials) or a bare site of at least two labels that is not a public suffix or a shared host (`github.io`,
  `vercel.app` and the like), so an entry cannot match every site under a suffix.
- **Monos change the vault.** `app vault.add {name, value, origin?, username?, note?}`, `vault.update {name, newName?,
  value?, origin?, username?, note?}` and `vault.remove {name}` (`name` is the entry name or id); the CLI passes the
  input on stdin with `--input -` so a value is not on a command line. A new value, a rename and a removal run and are
  logged; moving an existing entry to another site (`vault.update` with `origin`) is refused for a Mono
  (`autonomy::vault_moves_site`): only the owner does that, so no page or device can have a value re-pointed and
  typed elsewhere through a Mono. From the PWA a removal or a new site or value needs a fresh passkey ticket (scope
  `vault`, `autonomy::vault_change_needs_ticket`); a phone is refused. A note is visible to every Mono: never put a secret in it. A value goes straight
  into storage and is never answered back. The value is in the Mono's own tool call, as is any password the user types
  in the chat: the Mono saves such a password to the vault and types it from there.
- **The user** manages the vault in Settings > Vault on the desktop and on the PWA's Vault page: values hidden, add,
  edit, delete. Revealing a value needs the desktop's confirm, or on the PWA a fresh passkey ticket (`vault.reveal`,
  refused for a phone and without a ticket).
- **The action log** records every `vault.add`, `vault.update`, `vault.remove` (class Vault) and every
  `browser_fill_secret` (`vault.fill`, class Vault) with the entry's name, site and username, never the value or the
  note.
- Limits: 500 entries, name 120 characters, site and username 512, note 2000, value 8192 bytes.
- Known limits: the Mono's own `vault.add` or `vault.update` call holds the value it saves, so that value is in the
  Mono's transcript (the action log never holds it and a retry receipt fingerprints only its length). The in-memory copies made while
  typing are not all zeroized.

## Emailed one-time codes

`browser_fill_emailed_code {ref, mail_tab}` (`browser/ardia/upstream/emailed_code.rs`), offered and allowed at Full auto
only. `ref` is the code field on the current tab, `mail_tab` the tab where the mail is open. zptah reads the mail, picks
the code and types it on the path of a vault value: stdin, scrubbed from every later browser result, no screenshots.

- **Refused**: no form sent by the Mono on this site in the last 15 minutes; a mail older than that form; a sender of
  another site; a page that is not https, or is a banking, payment, government, checkout, password, two-step
  verification or recovery page, a page that lets a device, an app or another account in (`/login/device`, "Authorize
  your device", "Link your account", also in Vietnamese), or the sign-in of a mailbox; a mail about one of those, where a
  reset notice counts anywhere in the body and "if this wasn't you, change your password" or "Forgot your password?" in
  a footer does not; "Activate your account" and "Verify your email" are ordinary sign-ups, while a "Device verification" page at a
  sign-in is refused like the other device pages, and so is `/activate/...` when neither the address nor the page says
  that it activates the account. The whole page is read for it, not only the text beside the field: the headings the
  field stands under, and any text that says so clearly ("Authorize your device only if you started this", "Enter the
  code on your TV screen"), but not the navigation, the footer, a sidebar or a frame. The whole mail is read the same
  way ("Acme wants to access your account", "Link your account with Acme", "Sign in to your TV"); a field that is not a one-time
  code field, or is inside a frame; a mail with no code or more than one. The page checks run on the fresh read and again after a card.
- **Asks** (credential entry: at every level, never granted, answered on the computer only): a mail site other than
  Gmail, or a sender or time zptah could not read; a page and a sender that only share a name above them (they may be
  two customers of one service); a click at a point or a flow run on the site in that time (zptah did not read what it
  sent); a page or mail that looks like an injection; a page or a mail that names a device, an app or another account
  away from the code so that zptah cannot tell what it means ("Connect your devices"; "you can connect your devices
  later" is only in passing and asks nothing). A browser rule about `credential_entry` applies too.
- **Sender**: the `email` attribute of the name in Gmail's message header, never the body. It is confirmed when it is the
  page's host (without `www.`) or a name under it, or when the page is a usual name of the sender's site (`app.`,
  `login.`, `accounts.` and the like). The time comes from Gmail's message id.
- **Trusted sites** change none of the refusals. They drop one card, the last one above (a device, an app or an account
  named somewhere); the others stay: trusting a page says nothing about whose code it is given.
- **Log**: `browser.emailedCode` (class Browser) with the site and the sender's domain, done or refused, never the code.
- **Known limits**: the Mono may see the code in the inbox list or by reading the mail itself, so it can be in its
  transcript. A code split over several one-character fields is not supported. A From address can be forged, and a site
  that mails comments or invitations sends a stranger's text from its real address: that puts the stranger's code on the
  real site. A device or app authorization code would give them the user's account, so such pages are refused; they are
  told by their address and words, and one that says neither, or says it only in a frame or on a button outside the form,
  is not recognised. A code shorter than 6 characters is
  hidden in later results only where it stands alone, not in a ref, a price or an address, unless the word before it
  names it (`?code=1234`); the logs hide it in addresses too. Gmail's page structure and message id are not a documented interface: when
  they change, zptah asks or refuses.

## What else holds

- **Chief proposals.** A `sessions.send` or `sessions.start` that carries a `proposalId` (an owner command relayed by
  the Chief) runs only what the owner approved on the Chief's card: the prompt must contain the confirmed text
  unchanged, the context around it is at most 4000 bytes, and a `goal`, `target`, `runtimeMode`, `account` or `model`
  beside it is refused (`autonomy::bound_call_refusal`, `chief::check_bound_send`). The context is no longer scanned
  for merge or force-push asks.
- **The nightly check** stays read only: the gate refuses every app action of its run that is not a read, its own
  notes included, and the run starts with read-only provider access and without the Mono's browser
  ([`mono-playbook.md`](mono-playbook.md)).
- **Undeclared actions.** Every app action is declared in `autonomy::ACTIONS` as a read, an own change or a change of
  one class (Coding sessions, Terminals, Cloud workspaces, Projects and folders, Today, Habits, Workflows, Other Monos,
  App updates, Browser, Vault). A test fails for an action the app accepts that is not declared; the gate still lets an
  undeclared one through and logs it under the class "none" (the app refuses an action it does not know). The classes
  are data for the action log.
- A call the app refuses anyway is refused with its reason and logged. `projects.add` still refuses the home folder,
  system folders and secret folders such as `~/.ssh`, `~/.aws` and `~/Library` (`project_add::resolve`), although it
  no longer asks.

## Stored settings

A roster saved with an `autonomy` field (or Mono actions with a `category`, or `quickTurns`) still loads; those fields
are ignored and dropped on the next save. A paired device that still sends `autonomy` in `mono.update` has it
ignored. Action log rows written under a removed rule keep its id and show its title marked "(removed)".

## Intent

Every app action takes `intent {why?, basedOn?}` (text, at most 500 characters each). The app takes it out before the
action reads its input and keeps it for the action log. `intent.task` (a task category before #316) is still accepted
and kept in the log, so a Mono that learned it is not refused.

## Audit trail

Every app action of a Mono that changes something writes rows to the Mono's action log
(`crates/monocode-core/src/mono/action_log.rs`, table `mono_actions_log`). Reads are not logged; the Mono's own state
(memory, board, checkpoint) is, under "Its own notes". So is every vault change and every vault fill (above).

- A row says what was done (the action in words and its target), why and based on what (the call's `intent`), the
  autonomy level it ran at (always Act since #316; older rows keep theirs, and the log shows a level only when it is
  not Act), the hard rule involved, a short result, and who let it run and when: no approval needed, or (on rows written before #316) the owner on the computer, on a paired device or on a Chief
  card.
- Outcomes: done, failed, refused. Rows written before #316 may also be waiting for you, declined or no answer (the
  app-action approval cards were removed with the rules that opened them).
- Never changed, only expired: a trigger aborts every UPDATE, so a row is never rewritten. Rows are kept 180 days and
  at most 5000 per Mono (older ones are deleted as the Mono writes), and a deleted Mono's rows go with it. Terminal
  input is stored only as its length. "Show older" pages back past the first 200 rows. A row is written off the UI
  thread and never blocks or fails the action; a read-only store drops it.
- Secrets masked by pattern: every text is masked with the terminal-output redaction and clipped before it is
  written. It catches known shapes (vendor tokens, private keys, `password=...`), not an arbitrary password,
  which is why terminal input is kept only as its length.
- Desktop: the Mono's Settings > Action log page, filtered by class and outcome, newest first, with "Show older".
- PWA: the Mono's profile > Action log (`mono.actionLog`, a read for any device whose selection holds the Mono),
  filtered by class and outcome.

Browser actions keep their own trail (Settings > Browser), which this log does not repeat, except an emailed code
(`browser.emailedCode`).
