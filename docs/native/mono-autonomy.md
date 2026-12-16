# Mono approvals and hard rules

What a Mono may do on its own through the app's actions (P2 of
[`docs/design/long-context-memory.md`](../design/long-context-memory.md)). The code is
`crates/monocode-core/src/mono/autonomy.rs` (rules, pure data) and the gate in
`crates/zptah-monos/src/monos/host.rs` (`app_call_gated`).

Every Mono acts on its own and reports, except where a hard rule asks the owner first. The autonomy levels (Observe,
Propose, Act), the per-class levels and the task categories of #290 were removed in #316: every Mono now does what the
Act level did, which was the default.

Stored settings: a roster saved with an `autonomy` field (or Mono actions with a `category`, or `quickTurns`) still
loads; those fields are ignored and dropped on the next save. A paired device that still sends `autonomy` in
`mono.update` has it ignored. Nothing else is lost: the action log keeps every row and its level.

## Classes

Every app action is declared in `autonomy::ACTIONS` as a read, an own change or a change of one class: Coding
sessions, Terminals, Cloud workspaces, Projects and folders, Today, Habits, Workflows, Other Monos, App updates and
Browser. A test fails for an action the app accepts that is not declared; an undeclared action asks the owner before
it runs. The classes are data for the action log, which files every row under one.

## Hard rules

They hold for every Mono and no setting relaxes them:

- Never merge a pull request.
- Never force-push.
- Payments always ask.
- Never type passwords, one-time codes or recovery codes.
- Never delete data without asking.
- Never widen its own access.

Where the app can see the action it asks first: deleting a session, a cloud workspace, a habit, a
workflow or a Today note; adding a project; a session prompt or goal, terminal input, Mono message or workflow
definition that asks to merge a pull request or to force-push; and `sessions.answer` approving a session's permission
prompt (or answering its question) that does. The text checks are best effort and catch explicit asks only: a merge
split across two `terminals.send` calls, `git -C dir push --force`, `gh api -X PUT .../pulls/N/merge` or "land PR #3"
can get past them, so the rules reduce the risk and do not guarantee "never". Only a negation right before the ask, in
the same clause, counts ("do not merge" does not ask; "no conflicts, merge PR #3" does). Payments and credentials are
enforced by the browser gate at every browser level. All six
rules are in the Mono's context.

The hard rules hold only what goes through the app's actions. The Mono's own shell and file tools, and any command it runs from them, are outside the gate: there "never" depends on the provider's own permission mode, not on these rules.

A session call that acts on a cloud instance (`sessions.start` with `target`, `sessions.archive` or `sessions.delete` with `cloud`) is filed under Cloud in the action log, and its card shows the goal and where it runs. A card raised by a hard rule starts with the words that matched (`asks: …`), so a merge step deep in a long workflow is visible.

An approval card for `sessions.answer` is bound to the request the owner saw: it shows that request's title and
detail, and when the session asks something else by the time the card is approved, nothing is answered and the chat is
told. A `sessions.send` or `sessions.start` that carries a `proposalId` (an owner command relayed by the Chief) skips
the card, because the owner approved it on the Chief's card, so it may only run what that card showed: the prompt
must contain the confirmed text unchanged, the context the Mono adds around it (at most 4000 bytes) is refused when it
asks to merge or force-push, and a `goal`, `target`, `runtimeMode`, `account` or `model` beside it is refused (a cloud
start therefore always goes through as a normal call). A call the
app would refuse anyway (for example `projects.add` with a path that cannot be added) is refused with its reason and
never opens a card.

A habit run or heartbeat that used to delete a session is now refused and reports it instead, because deleting data asks
the owner and an unattended run cannot wait for one.

## The approval card

The card is the browser approval card (`trust::approval`), drawn by the app from its own record: what the Mono wants
to do, the hard rule that asks, `intent.why` and `intent.basedOn`, and the details of the call (secrets masked). The
model cannot answer it. It is answered in the Mono's chat or, with Settings > Web app > remote approvals on, from the
PWA. A habit run or heartbeat cannot wait for an owner: an action that would ask is refused there and the run reports
it instead. An owner command relayed by the Chief was approved on its own card and is not asked again. A Mono has at
most 8 approval cards open at once; a call beyond that is refused until the owner answers one. A decline or no answer
in 30 minutes does nothing and tells the chat; an approval runs exactly the call and posts the result in the chat.

## Intent

Every app action takes `intent {why?, basedOn?}` (text, at most 500 characters each). The app takes it out before the
action reads its input; it is used for the card and the audit trail. `intent.task` (a task category before #316) is
still accepted and kept in the log, so a Mono that learned it is not refused.

## The Mono's context

The Mono's context carries an `<autonomy>` block with the hard rules and how to say why. It never changes, so the
prompt cache is kept.

## Audit trail

Every app action of a Mono that changes something writes rows to the Mono's action log
(`crates/monocode-core/src/mono/action_log.rs`, table `mono_actions_log`). Reads are not logged; the Mono's own state
(memory, board, checkpoint) is, under "Its own notes".

- A row says what was done (the action in words and its target), why and based on what (the call's `intent`), the
  autonomy level it ran at (always Act since #316; older rows keep theirs, and the log shows a level only when it is
  not Act), the hard rule that made it ask, the approval card, a short result, and
  who let it run and when: no approval needed (no hard rule asked), the owner on the computer, the owner on a paired
  device, or the owner on a Chief card.
- Outcomes: done, failed, refused (the app refused the call, or no card could be shown), waiting for you (a card opened), declined,
  no answer (the card timed out or was withdrawn). A card writes its waiting row when it opens and a second row when
  it ends, so nothing waits in memory for an answer.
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
