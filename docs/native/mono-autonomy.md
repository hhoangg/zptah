# Mono hard rules

What a Mono may do on its own (P2 of
[`docs/design/long-context-memory.md`](../design/long-context-memory.md)). The code is
`crates/monocode-core/src/mono/autonomy.rs` (the rules and the app-action classes, pure data), the gate in
`crates/zptah-monos/src/monos/host.rs` (`app_call_gated`) and the browser gate
(`crates/monocode-core/src/mono/browser/ardia/upstream/judge.rs`, `browser/dev_passwords.rs`).

Every Mono acts on its own and reports. #316 removed the autonomy levels (Observe, Propose, Act), the per-class levels
and the task categories of #290, and every hard rule of the app's actions: merging a pull request, force-pushing,
deleting sessions, cloud workspaces, habits, workflows or Today notes, adding a project, and `sessions.answer`
approving such a prompt no longer ask the owner, and a habit run or heartbeat is no longer refused for them. Two
rules remain, both enforced by the browser.

## The two hard rules

They hold for every Mono at every browser level, and no setting relaxes them except the development-site list below.
Both are in the Mono's context (`<autonomy>`) and shown read only on the desktop (Mono settings > Browser > Hard rules)
and the PWA (`mono.get` `hardRules`).

1. **Payments always ask.** In the browser a payment, a card number, an act on a banking or payment site, or sending a
   payment page again (reload, back or forward onto the answer of an order, checkout or payment form) opens an
   approval card, even at Full auto.
2. **Never type passwords, one-time codes or recovery codes.** Typing into a password, one-time code or recovery code
   field is refused at every browser level, and the user is told to do it themselves. The one exception is below.

## Passwords on development sites

Each Mono's browser setting has a list of development sites, empty by default (`MonoBrowser::dev_password_origins`).
Only on a page whose address matches an entry may the Mono type a password into a password field.

- An entry is an origin (`https://staging.example.com`, `http://localhost:3000`), an origin with any port
  (`http://localhost:*`) or a host suffix (`*.test`: any http or https page on `test` or a host ending in `.test`, on
  any port). Anything with a path, a query, a credential or another scheme is refused. At most 20 entries.
- Only a field the page marks as a password (`type=password` or a password `autocomplete`) qualifies, and only when
  nothing about it reads like a code (a `one-time-code` autocomplete, or a name, label, id or placeholder such as
  "code", "OTP", "2FA", "PIN", "recovery" or "backup"). One-time codes and recovery codes stay refused everywhere.
- Each password typed this way writes a row to the Mono's action log (`browser.devPassword`, class Browser, rule
  `no-credentials`, approved by "Your development sites list") with the site and the entry that allowed it, never the
  value. The browser's own activity trail keeps only the length of what was typed, as for every field.
- Only the user changes the list: on the desktop in Mono settings > Browser > Passwords on development sites, and on
  the PWA through `mono.browserUpdate` `addDevPassword` (a raise: it needs the same fresh passkey ticket as other
  browser raises) and `removeDevPassword` (a lowering: Control is enough). The Mono has no action that changes it.
- Saved flows are unchanged: a flow step that types into a password or code field is still refused.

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
  App updates, Browser). A test fails for an action the app accepts that is not declared, and the gate refuses an
  undeclared one. The classes are data for the action log.
- A call the app refuses anyway (for example `projects.add` with a path that cannot be added) is refused with its
  reason and logged.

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
(memory, board, checkpoint) is, under "Its own notes". So is every password typed on a development site (above).

- A row says what was done (the action in words and its target), why and based on what (the call's `intent`), the
  autonomy level it ran at (always Act since #316; older rows keep theirs, and the log shows a level only when it is
  not Act), the hard rule involved, a short result, and who let it run and when: no approval needed, the
  development sites list, or (on rows written before #316) the owner on the computer, on a paired device or on a Chief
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

Browser actions keep their own trail (Settings > Browser), which this log does not repeat.
