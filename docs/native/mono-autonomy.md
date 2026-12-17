# Mono hard rules and the zptah Vault

What a Mono may do on its own (P2 of
[`docs/design/long-context-memory.md`](../design/long-context-memory.md)). The code is
`crates/monocode-core/src/mono/autonomy.rs` (the rule and the app-action classes, pure data), the gate in
`crates/zptah-monos/src/monos/host.rs` (`app_call_gated`), the browser gate
(`crates/monocode-core/src/mono/browser/ardia/upstream/judge.rs`) and the vault
(`crates/monocode-core/src/mono/vault.rs`).

Every Mono acts on its own and reports. #316 removed the autonomy levels (Observe, Propose, Act), the per-class levels
and the task categories of #290, and the "never widen its own access" rule (adding a project no longer asks). A Mono
set to Observe or Propose before #316 now acts on its own like every Mono; only the hard rules below still stop it.
The other hard rules stay until the repository owner decides otherwise in #316.

## The hard rules

They hold for every Mono, and no setting relaxes them. All are in the Mono's context (`<autonomy>`) and shown read only
on the desktop (Mono settings > Browser > Hard rules) and the PWA (`mono.profile` `hardRules`).

1. **Never merge a pull request.** A session prompt or goal, terminal input, Mono message, workflow step or
   `sessions.answer` approving such a request that asks to merge waits for the owner's approval card
   (`autonomy::hard_rule`, `rule_in_text`; "do not merge" is not an ask).
2. **Never force-push.** The same, for a force-push.
3. **Never delete data without asking.** Deleting a session, a cloud workspace (`cloud.delete`, `sessions.archive` with
   `cloud: delete`), a habit, a workflow or a Today note waits for the owner's approval card.

   A card runs exactly the call the owner approved, as the Mono, and posts the result in the Mono's chat; a declined or
   expired card does nothing. A habit run or heartbeat has nobody to ask, so such a call is refused there. A Mono has
   at most 8 cards open at once. A `sessions.answer` card is bound to the request the owner was shown and refuses one
   that changed since.
4. **Payments always ask.** In the browser a payment, a card number, an act on a banking or payment site, or sending a
   payment page again (reload, back or forward onto the answer of an order, checkout or payment form) opens an
   approval card, even at Full auto.
5. **Never type passwords, one-time codes or recovery codes.** Typing into a password, one-time code or recovery code
   field is refused at every browser level, and the user is told to do it themselves. The one exception is a value
   typed from the zptah Vault with `browser_fill_secret` (below).
6. **Never remove a vault entry or change its site or value without asking.** A Mono's `vault.remove`, or a
   `vault.update` that changes an entry's site or value, opens an approval card (`autonomy::vault_change_asks`). The
   card names the entry and says "a new value (hidden)", never the value. On the PWA the same changes need a fresh
   passkey ticket (scope `vault`); a phone is refused.

## The zptah Vault

One vault for the whole app; every Mono can use every entry.

- **An entry** has a name (unique, case-insensitive), an optional site and username, a note, and a secret value (a
  password, a one-time code seed or any other secret). The value is sealed with AES-256-GCM under the key every stored
  credential of the native store uses (`credentials.key` next to the database, `accounts::sealed`), bound to the entry
  id; nothing is macOS-only. Table `vault_entries` in the native store database.
- **Monos use values without seeing them.** `app vault.list` answers names, sites, usernames, notes and times only.
  The browser tool `browser_fill_secret {ref, entry}` reads the value inside the app and types it into the field like
  `browser_fill` (same gate, same payment rule); the value is taken out of the answer, the browser trail keeps only a
  summary with the entry name, and an error that quotes it is scrubbed. It is typed only on the entry's own site (a
  full origin matches exactly; a bare site matches it and its subdomains over https; an entry with no site is typed
  nowhere) and only into a password or one-time code field whose kind zptah could read. The value goes to Ardia on
  stdin (`ardia browse ... batch --bail`, one JSON line), never as a command-line argument. Once a value was typed in a
  browser conversation, every later tool result of that conversation is scrubbed of it (a snapshot shows
  `[vault value]`) and `browser_screenshot` is refused there. A site must be an http(s) origin (no path, query,
  credentials) or a bare site of at least two labels that is not a public suffix or a shared host (`github.io`,
  `vercel.app` and the like), so an entry cannot match every site under a suffix.
- **Monos change the vault.** `app vault.add {name, value, origin?, username?, note?}`, `vault.update {name, newName?,
  value?, origin?, username?, note?}` and `vault.remove {name}` (`name` is the entry name or id); the CLI passes the
  input on stdin with `--input -` so a value is not on a command line. Removing an entry or changing its site or value
  asks first (rule 6). A note is visible to every Mono: never put a secret in it. A value goes straight
  into storage and is never answered back. The value is in the Mono's own tool call, as is any password the user types
  in the chat: the Mono may use such a password directly or save it.
- **The user** manages the vault in Settings > Vault on the desktop and on the PWA's Vault page: values hidden, add,
  edit, delete. Revealing a value needs the desktop's confirm, or on the PWA a fresh passkey ticket (`vault.reveal`,
  refused for a phone and without a ticket).
- **The action log** records every `vault.add`, `vault.update`, `vault.remove` (class Vault) and every
  `browser_fill_secret` (`vault.fill`, class Vault) with the entry's name, site and username, never the value or the
  note.
- Limits: 500 entries, name 120 characters, site and username 512, note 2000, value 8192 bytes.
- Known limits: the Mono's own `vault.add` or `vault.update` call holds the value it saves, so that value is in the
  Mono's transcript (an approval card and the action log fingerprint only its length). The in-memory copies made while
  typing are not all zeroized.

## What else holds

- **Chief proposals.** A `sessions.send` or `sessions.start` that carries a `proposalId` (an owner command relayed by
  the Chief) runs only what the owner approved on the Chief's card: the prompt must contain the confirmed text
  unchanged, the context around it is at most 4000 bytes, and a `goal`, `target`, `runtimeMode`, `account` or `model`
  beside it is refused (`autonomy::bound_call_refusal`, `chief::check_bound_send`). The context around the confirmed
  text may not ask to merge or force-push.
- **The nightly check** stays read only: the gate refuses every app action of its run that is not a read, its own
  notes included, and the run starts with read-only provider access and without the Mono's browser
  ([`mono-playbook.md`](mono-playbook.md)).
- **Undeclared actions.** Every app action is declared in `autonomy::ACTIONS` as a read, an own change or a change of
  one class (Coding sessions, Terminals, Cloud workspaces, Projects and folders, Today, Habits, Workflows, Other Monos,
  App updates, Browser, Vault). A test fails for an action the app accepts that is not declared, and the gate refuses an
  undeclared one. The classes are data for the action log.
- A call the app refuses anyway (for example `projects.add` with a path that cannot be added) is refused with its
  reason and logged.

## Stored settings

A roster saved with an `autonomy` field (or Mono actions with a `category`, or `quickTurns`) still loads; those fields
are ignored and dropped on the next save. A paired device that still sends `autonomy` in `mono.update` has it
ignored. Action log rows written under the removed "never widen its own access" rule keep its id and show its title
marked "(removed)".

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
  not Act), the hard rule involved, a short result, and who let it run and when: no approval needed, or the owner on
  the computer, on a paired device or on a Chief card.
- Outcomes: waiting for you, done, failed, declined, no answer, refused.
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

Browser actions keep their own trail (Settings > Browser), which this log does not repeat.
