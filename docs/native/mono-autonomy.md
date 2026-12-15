# Mono autonomy

How far a Mono goes on its own (P2 of [`docs/design/long-context-memory.md`](../design/long-context-memory.md)).
The code is `crates/monocode-core/src/mono/autonomy.rs` (rules, pure data) and the gate in
`crates/zptah-monos/src/monos/host.rs` (`app_call_gated`).

## Levels

| Level | What the app does with an app action that changes something |
|---|---|
| Observe | Refuses it; the Mono reads and reports only. |
| Propose | Answers the call with `status: "waitingForApproval"` and opens an approval card. The action runs, exactly as called, only when the owner approves; the result is posted in the Mono's chat. A decline or no answer in 30 minutes does nothing and tells the chat. |
| Act | Runs it (what every Mono did before). The default. |

Reading, and changes to the Mono's own state (notes, artifacts, memory, soul, checkpoint, task board, chat cards),
are allowed at every level.

## Classes and task categories

Every app action is declared in `autonomy::ACTIONS` as a read, an own change or a change of one class: Coding
sessions, Terminals, Cloud workspaces, Projects and folders, Today, Habits, Workflows, Other Monos, App updates and
Browser. A test fails for an action the app accepts that is not declared; an undeclared action never runs above
Propose.

The Mono's level applies to every class without a level of its own. Task categories are named by the user (for
example "review fixes" = Act, "VPS upgrades" = Propose). The Mono names one in `intent.task` when an action is part of
such work, and its level then applies too. A task category can only lower the level of a class, never raise it,
because the model chooses which one to name.

The Browser class caps the browser trust level (`autonomy::browser_cap`): Observe makes the browser read only,
Propose never runs on full auto (risky steps ask), Act keeps the browser's own level.

## Hard rules

They hold at every level and no setting relaxes them:

- Never merge a pull request.
- Never force-push.
- Payments always ask.
- Never type passwords, one-time codes or recovery codes.
- Never delete data without asking.
- Never widen its own access.

Where the app can see the action it asks first, even at Act: deleting a session, a cloud workspace, a habit, a
workflow or a Today note; adding a project; a session prompt or goal, terminal input, Mono message or workflow
definition that asks to merge a pull request or to force-push; and `sessions.answer` approving a session's permission
prompt (or answering its question) that does. The text checks are best effort and catch explicit asks only: a merge
split across two `terminals.send` calls, `git -C dir push --force`, `gh api -X PUT .../pulls/N/merge` or "land PR #3"
can get past them, so the rules reduce the risk and do not guarantee "never". Only a negation right before the ask, in
the same clause, counts ("do not merge" does not ask; "no conflicts, merge PR #3" does). Payments and credentials are
enforced by the browser gate at every browser level. At Observe these actions are refused like any change. All six
rules are in the Mono's context.

The hard rules hold only what goes through the app's actions. The Mono's own shell and file tools, and any command it runs from them, are outside the gate: there "never" depends on the provider's own permission mode, not on these rules.

A session call that acts on a cloud instance (`sessions.start` with `target`, `sessions.archive` or `sessions.delete` with `cloud`) runs at the lower of the Sessions and Cloud levels, and its card shows the goal and where it runs. A card raised by a hard rule starts with the words that matched (`asks: …`), so a merge step deep in a long workflow is visible.

An approval card for `sessions.answer` is bound to the request the owner saw: it shows that request's title and
detail, and when the session asks something else by the time the card is approved, nothing is answered and the chat is
told. A `sessions.send` or `sessions.start` that carries a `proposalId` (an owner command relayed by the Chief) skips
the levels, because the owner approved it on the Chief's card, so it may only run what that card showed: the prompt
must contain the confirmed text unchanged, the context the Mono adds around it (at most 4000 bytes) is refused when it
asks to merge or force-push, and a `goal`, `target`, `runtimeMode`, `account`, `harness` or `model` beside it is refused (a cloud
start therefore always goes through the Cloud class as a normal call). A call the
app would refuse anyway (for example `projects.add` with a path that cannot be added) is refused with its reason and
never opens a card.

A habit run or heartbeat that used to delete a session is now refused and reports it instead, because deleting data asks
the owner and an unattended run cannot wait for one.

## The approval card

The card is the browser approval card (`trust::approval`), drawn by the app from its own record: what the Mono wants
to do, the class and level or the hard rule, the task category, `intent.why` and `intent.basedOn`, and the details of
the call (secrets masked). The model cannot answer it. It is answered in the Mono's chat or, with Settings > Web app
> remote approvals on, from the PWA. A habit run or heartbeat cannot wait for an owner: an action that would ask is
refused there and the run reports it instead. An owner command relayed by the Chief was approved on its own card and
is not asked again. A Mono has at most 8 autonomy cards open at once; a call beyond that is refused until the owner
answers one.

## Intent

Every app action takes `intent {why?, basedOn?, task?}` (text, at most 500 characters each). The app takes it out
before the action reads its input; it is used for the card and the audit trail.

## Where it is set

- Desktop: the Mono's Settings > Autonomy (level, a level per class, task categories, the hard rules as text).
- PWA: Edit Mono > Autonomy. A paired device may only lower autonomy (`mono.update` `autonomy`); any raise is refused
  by the app (`Autonomy::only_lowers`). Raising is done on the computer.
- The Mono's context carries an `<autonomy>` block with its levels, task categories and the hard rules. It changes
  only when the settings do, so the prompt cache is kept.
