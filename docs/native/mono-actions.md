# Mono actions

P2 of [`docs/design/long-context-memory.md`](../design/long-context-memory.md). Code:
`crates/monocode-core/src/mono/quick_actions.rs`, the desktop page and buttons
`crates/zptah-monos/src/monos/quick_actions_ui.rs`.

A Mono action is a one-click button for something the user asks a Mono often, such as "Review open PRs" or "Summarize
today". Each Mono has its own, at most 12.

## Defining them

Desktop: Mono settings > Actions. Each action has:

- **Name.** 1 to 40 visible characters. This is the button's label.
- **Prompt template.** 1 to 4,000 characters. `{{date}}` (`YYYY-MM-DD`), `{{time}}` (`HH:MM`, local) and `{{mono}}`
  (the Mono's name) are filled in when it runs; anything else is sent as written.

The page lists the actions with Run, Edit and Remove. The actions are saved with the Mono (`quickActions` in the
roster). The PWA cannot define or change them.

## Running them

- **Desktop.** The Overview tab shows the Mono's actions as a row of buttons under its name. Settings > Actions has a
  Run button per action too.
- **PWA.** The Mono profile lists them under Actions. Run calls `mono.runAction`
  (Control). A read-only device sees the list without Run. Only a device that has this Mono in its selection gets the
  list (with each action's prompt template) or can run one: `mono.get` and `mono.runAction` refuse any other Mono.
  Keep hosts and tokens out of templates, since every such device shows them.

A run queues the expanded prompt in the Mono's chat as the user's message, through the same outbox as a message the
user typed. It runs only when the chat is idle: a message sent into a running turn would join that turn instead of
starting its own, so a click while the Mono works is refused with "The Mono is busy". The message starts with
`[Action: <name>]`.

## Approvals

The turn runs like any other: the payment hard rule of the browser holds as always (see [`mono-autonomy.md`](mono-autonomy.md)). Actions
could carry a task category that capped their turn's autonomy level; the levels and categories were removed in #316,
and a `category` saved with an action is ignored.
