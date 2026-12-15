# Mono actions

P2 of [`docs/design/long-context-memory.md`](../design/long-context-memory.md). Code:
`crates/monocode-core/src/mono/quick_actions.rs`, the desktop page and buttons
`crates/zptah-monos/src/monos/quick_actions_ui.rs`, the cap at the gate in `crates/zptah-monos/src/monos/host.rs`
(`app_call_gated`).

A Mono action is a one-click button for something the user asks a Mono often, such as "Review open PRs" or "Summarize
today". Each Mono has its own, at most 12.

## Defining them

Desktop: Mono settings > Actions. Each action has:

- **Name.** 1 to 40 visible characters. This is the button's label.
- **Prompt template.** 1 to 4,000 characters. `{{date}}` (`YYYY-MM-DD`), `{{time}}` (`HH:MM`, local) and `{{mono}}`
  (the Mono's name) are filled in when it runs; anything else is sent as written.
- **Task category** (optional). One of the task categories of the Mono's Settings > Autonomy. While the action runs,
  that category's level caps the Mono (see below).

The page lists the actions with Run, Edit and Remove. The actions are saved with the Mono (`quickActions` in the
roster). The PWA cannot define or change them.

## Running them

- **Desktop.** The Overview tab shows the Mono's actions as a row of buttons under its name. Settings > Actions has a
  Run button per action too.
- **PWA.** The Mono profile lists them under Actions, with their category and level. Run calls `mono.runAction`
  (Control). A read-only device sees the list without Run. Only a device that has this Mono in its selection gets the
  list (with each action's prompt template) or can run one: `mono.get` and `mono.runAction` refuse any other Mono.
  Keep hosts and tokens out of templates, since every such device shows them.

A run queues the expanded prompt in the Mono's chat as the user's message, through the same outbox as a message the
user typed. It runs only when the chat is idle: a message sent into a running turn would join that turn, which runs at
the Mono's own levels, so a click while the Mono works is refused with "The Mono is busy". The message starts with `[Action: <name>]`, and when the action
has a category it also says the cap, for example `Autonomy for this turn: Propose (VPS upgrades).`

## Autonomy

While that message is the one in flight in the Mono's chat, the gate caps every class at the category's level
(`quick_actions::capped`). A call without its own `intent.task` is recorded under the action's category, so the action
log shows it. The Mono can name another category, which can only lower the level further.

- The cap only lowers. An action in a Propose category makes a Mono at Act ask on a card. An action in an Act category
  does not raise a Mono at Observe or Propose.
- The hard rules hold as always.
- An action with no category runs at the Mono's own levels.
- An action whose category was removed from Autonomy does not run. The desktop and the PWA say so, and nothing is
  sent.
- The cap ends with the turn. It is saved with the Mono (`quickTurns` in the roster, by message id), so it still holds
  after a restart and when a failed message is put back and sent again.

The cap covers what the app gates (the app actions of `mono::autonomy`). The browser keeps its own trust level, which
the Browser class already caps.
