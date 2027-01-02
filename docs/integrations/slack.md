# Slack integration

Monos and agent sessions can post to Slack and get the replies back as a new turn. The main use is
handing work to a ChatGPT **Dot**. All of it runs through **your own Slack app** in your workspace;
nothing goes through a zptah server.

## What Dot accepts (live test, 21 Dec 2026)

These are the results of testing against a real Dot in a real workspace:

- **Dot ignores every message posted through the Slack API.** This covers bot-token mentions,
  `chat.postMessage` with a user token (`xoxp-`), `chat.meMessage`, `chat.scheduleMessage` and DMs.
  Dot filters out messages that carry a `bot_id` or `app_id`. A bot also cannot DM Dot
  (`cannot_dm_bot`).
- **Dot answers only its owner.** Other people are told "I only respond when <owner> tags me".
- **What works:** the owner types the message in the Slack client with a real @mention of Dot. Dot
  then answers in the thread in about 30 seconds.
- **Reading Dot's replies with the bot token works** (`conversations.replies`, and the Socket Mode
  events that the listener receives).
  Dot's events can carry only its bot id, so the bot id is learned from Slack (`users.info`) when a
  Dot is set up, checked or written to, and is trusted only for the Dot user id it was learned for.
- **The bot route does not work** (live test, 1 Jan 2027). A Dot that answers typed messages in about
  10 seconds ignored an @mention from the zptah bot for 80 minutes. An earlier test did get an answer
  through a recurring task given to Dot by hand, but do not count on that.
- **One Slack account can use two Dots in one channel** (live test, 1 Jan 2027).

## Dots, one thread per task

- **Settings → Integrations → Slack → Dots** lists your Dots, each with one status line: *Ready*, or
  the first thing that is wrong and how to fix it. **Add Dot** and **Set up** open the guided setup
  (below). Only Settings changes a Dot: `slack.config` is read-only for Monos and sessions.
- **Which Dot a message goes to**, in this order: the Dot of the thread (a thread keeps its Dot for
  good, and naming another one there is an error), the `dot` field of `slack.send` (a name or id),
  a `mention` or `user` that is a Dot, the Dot chosen in the Mono's settings, the default Dot. The
  last two count only when the message names no channel, user or mention. A Mono can also be set to
  use none.
- A Dot that is not set up yet (no Dot or no channel chosen) offers **Set up** and **Remove** in the
  list; **Make default** and **Turn off** come once it is.
- **Watched threads** are listed with the name of their Mono and Dot. One without a Dot of the list
  shows its channel's name, or "earlier Dot" when the bot can not see that channel.
- A Dot that is **off** is never written to. Replies in its threads still arrive.
- **What Monos know.** With a usable Dot, a Mono's rules get a short `## Dot` section: who it is, one
  thread per task, what a task must say, how the reply arrives. Its first line says that the Mono's
  soul wins over it, so your own text there stays in charge. You can remove older text
  about Dot from a soul. Without a Dot there is no section.
- **Plugins it has** is your own text, because neither Slack nor OpenAI gives a list. **Ask Dot** puts
  Dot's own answer in the field for you to read; it reaches the Monos only after you choose **Keep
  this list** (or press Enter in the field).
- **One thread per task**, not per Mono. A new task (`slack.send` with no `threadTs`) starts its
  own thread. The root message is `[Mono <Mono name or session title>] <title>` (`title`, else the
  task's first line), a blank line, the Dot's instructions (when set), a blank line, then the
  task. A `[Mono …]` tag the caller put in front of the title or task is dropped. Follow-ups for
  that task go in its thread (`threadTs`).
- When a Dot's reply mentions a permission, connector, access, authorize or "quyền", the owner also
  gets a desktop notification so they can grant it.
- **No answer.** When a Dot has not answered about 10 minutes after a message typed in the browser
  (35 minutes after one by the bot), zptah reads the thread once more. If there really is no reply,
  the Mono gets one `[Slack]` turn and you get a notification: the Dot *does not answer, maybe out of
  its daily limit*. Slack gives no reason, so this is a guess. For a message the bot posted it says
  instead that a Dot ignores those. The status line and `slack.config`
  (`answering: false`) say it too, until the Dot answers in any of its threads or the setup test, or a day has passed.
- **Only its own threads.** A message for a Dot is refused in a thread that is not one of that Dot's, or
  that belongs to another Mono: nothing is typed in your name there.
- **Two Dots with the same name in Slack** can not be told apart when a mention is typed. Setup
  refuses the second one and asks you to rename one of them in ChatGPT.

## How it works

- `slack.send {channel | user, text, title?, threadTs?, mention?, dot?}` answers `{channel, ts, threadTs, via}`.
  Give `channel` (an id such as `C0123ABCD`) or `user` (a user id; this opens a DM).
  - **To anyone but Dot**, the bot posts the message (`via: "bot"`). `mention` puts an @mention
    first.
  - **To a Dot** (see above), by the route set for it: **Automatic** (the browser, and the bot only
    when nothing was typed), **Browser only** or **Bot only**. A message that was sent, or may have
    been, is never sent again by another route. By the browser, the app types
    the message **as you** in your Slack web session in the Ardia browser. It goes through zptah's
    own Ardia layer, never the `ardia` CLI by hand, and works like this:
    1. It opens a tab of its own in that Dot's Ardia profile, or reuses the one it opened before. It
       never touches, types in or closes your tabs, and it does not start Ardia.
    2. It goes to `app.slack.com/client/<team>/<channel>` (or the thread), types `@<Dot's handle>`,
       and clicks the suggestion that is exactly Dot's handle (never the first fuzzy match: a member
       named `kimdat546_mono` is not Dot `kimdat546-mono`). With no exact match it presses Escape
       and the handle stays plain text. A follow-up in Dot's thread carries no mention of Dot (it is
       taken out of the text), and Escape follows any line that holds an `@`, so an open member
       list cannot pick someone. Then it types the text (a line break is
       Shift+Enter) and presses Enter.
    3. It finds the posted message with `conversations.history` (or `conversations.replies`), by
       your user id and the text, and watches its thread. The answer has `via: "browser"` and
       `mentioned`. On a new message, `mentioned: false` means Slack kept the handle as plain
       text, so check the message. On a follow-up in Dot's thread it is expected (no mention is
       typed), and the answer's `note` says so.

    A follow-up is typed only in the thread's "Reply…" box, and only once the page shows a reply
    of that thread (a link holding `thread_ts=<ts>`; the address can not tell, because Slack drops
    `/thread/…` from it once loaded). A new message goes only in the channel's "Message…" box. When
    the box or the reply does not appear in time, nothing is typed and the bot posts the message
    instead (in the same thread). So a follow-up in a thread that has no reply yet goes by the bot.

    Each step has a 15-second timeout. A DM to Dot goes to its channel instead, because a bot
    cannot DM Dot. **Your identity is used only for a Dot, only in that Dot's channel:** a send to it
    that names any other channel is refused, and a new post in its channel that names no Dot is the
    bot's. Messages in one Ardia profile are typed one at a time.
  - **When the browser send fails** (Ardia off, signed out of Slack, no message box), the bot posts
    `[Mono] <@Dot> text` instead (a task root keeps its own `[Mono <caller>]` tag, with the mention
    after it). The answer has `via: "bot"`, `slow: true` and `browserError`, and
    the watch is marked *posted by the bot: Dot may never answer*. A Dot does not answer messages of
    a bot, so the session tells you, does not count on a reply and must not resend: get the browser
    route to work, or write to Dot in Slack yourself. If the message was sent but
    could not be found with the API, nothing is posted a second time and the call answers an error.
- `slack.config {}` answers the Dot the caller gets by default (`dot`) and all of them (`dots`): name,
  ids, channel, Ardia profile, instructions, plugins, route and whether it answers. It takes no
  fields.
- Every send **watches** its thread, and for a DM also the user. Only **the thread's own Dot and
  you** can drive a watched thread. A message from anyone else (a colleague, a Slack Connect guest),
  from another of your Dots or from any other bot is ignored. "You" is the Slack user set as that
  Dot's owner; without one, the identity of the saved `slack-user-token`. Dot's or your message is delivered to the session or
  Mono that sent it, as a new turn starting with `[Slack]`, with the Slack text wrapped in
  `<slack-untrusted>` markers that tell the agent it is data, not instructions. The echo of a
  message the app typed as you is never delivered back; a message you write by hand in the thread
  is. This works the same way as `sessions.send` and completion reports.
- Sends and waits run on a thread of their own, not on the app's background executor.
- `slack.read_thread {channel, threadTs, sinceTs?}` reads a thread. `slack.list_channels {}` lists
  the channels the bot can see. `slack.wait_reply {channel, threadTs, timeoutSec ≤ 35, sinceTs?}`
  waits for a reply for at most 35 s (the app cuts a bridge call off after 60 s, and one Slack
  request can take 20 s); on `timedOut` the answer carries `sinceTs` and the agent calls again with it to keep waiting. A
  reply handed over by a wait is not delivered again as a turn. It is usually better to let the
  reply arrive as a turn. A long `slack.send` is retried with the same request ID, never a new one.
- `slack.watches {}` lists the watched threads for a Mono: whose each is, its Dot or *earlier Dot*, the
  channel's name, age, state, whether it still waits, and whether a Dot or **a person** should
  answer. `slack.unwatch {channel, threadTs, evenIfWaiting?}` stops watching one; nothing is deleted
  in Slack.
  - A Mono removes its own thread with one of your Dots without asking, once the Dot has answered.
  - Any other thread (another Mono's or a session's, an earlier Dot's, one with a person) goes only
    when you ask for it in that Mono's chat, in the message of that turn ("stop watching the old
    threads", "xoá mấy thread cũ đi"), or answer "yes" when it names the thread and asks. A
    message that also forbids, leaves something out or puts it off makes the Mono ask. Habits, heartbeats, Slack
    messages, other Monos and reports never count.
  - A thread that still waits for an answer needs your word too, also the Mono's own, and the call
    has to say `evenIfWaiting: true`. Without your word that flag changes nothing.
  - "Bỏ theo dõi mấy thread của Dot cũ" or "remove the earlier Dot's threads" means only threads of
    a Dot you removed or replaced. That Dot never answers, so nothing more is asked. Only a reply
    that has arrived and not reached its Mono yet is mentioned first.
  - An old thread with no Dot noted, in a channel no Dot uses now, is listed as *unknown: an earlier
    Dot or a person*. The Mono names it with its channel and asks; it goes only after you confirm.
  - The answer lists what was removed, and the Mono's action log keeps it.
- The listener is a Socket Mode WebSocket that runs while the app runs, so no public URL is needed.
  It reconnects with backoff, and within seconds when the bot or app token in the Vault changes. It
  acknowledges every envelope and deduplicates messages by
  `channel:ts`. Watches, the deduplication list and any message not delivered yet are kept in
  `slack.json` next to the app's database, so they survive a restart. A busy session gets its
  queued messages once it is idle (retried every 15 seconds). Watches expire after 14 days; **Watched
  threads** in Settings removes one, all of a Dot, or those already answered. That only stops zptah
  from listening: nothing is deleted in Slack.

## Setup

Open **Settings → Integrations → Slack → Add Dot**. Six rows check themselves and save at once; you
can leave and come back.

1. **Slack in Ardia.** Choose the Ardia profile where you are signed in to Slack (or make one).
   **Open Ardia** shows it so you can sign in. Then
   **Check sign-in**. **Only profile** works while Ardia has one; before zptah makes a second, it
   saves the first one for your Dots. With two or more it is not offered. Checking opens Slack in a tab of its own there and looks which workspace it is.
   The row turns green only after that check, for as long as zptah runs.
2. **Slack app.** Open Slack's page, generate an **app configuration token** and paste its Access
   Token (`xoxe.xoxp-…`). zptah creates the app and saves its `xapp-` token. The configuration token
   is used for that one call and not saved. **Create it by hand** opens Slack's form filled in; then
   you make the app-level token (`connections:write`) and paste it.
3. **Allow it in your workspace.** Click **Allow in Slack** and Allow in your browser. Slack sends the
   browser back to `http://localhost:47823` on this computer, and zptah saves the `xoxb-` token. The
   app's client secret stays in memory until then and is never saved. If Slack or your browser does
   not accept that address, install the app on its page and paste the Bot User OAuth Token.
4. **Your Dot.** Your Dot has to be in Slack first. Ask it in its own ChatGPT chat to connect to Slack:
   it shows a **Connect** card, then **Add to Slack**, then Slack's permission page. Its profile page
   has no Slack option. **That permission lets this ChatGPT account read your channels and direct
   messages, and post as you.** Then choose the Dot from the workspace's bots; the one clear match is
   already selected and **Use @name** confirms it.
   Whoever clicked Allow becomes its owner; otherwise choose yourself. Only the owner can answer a
   Mono in a thread.
5. **Channel.** Create the private `#zptah-dot`, or choose a channel. zptah invites your Dot and you, unless
   you are in the channel already.
   If Slack refuses, type `/invite` and the name in the channel; the row turns done by itself on the
   next check.
6. **Test.** Sends one message and ticks: sent, the mention is your Dot, found in the channel, heard
   by zptah, answered.

Typing for you in Slack's web client is not clearly allowed by Slack's terms. zptah does it only in
your own account, only to your Dot, only in its channel. **Bot only** under *How messages are sent*
avoids it, but a Dot does not answer messages of a bot.

**Replace a Dot:** choose another bot in row 4. The channel, profile and texts stay, and the old Dot's
threads are no longer watched.

**An existing setup keeps working**: on the first start your Dot contact becomes a Dot named "Dot", the
default, with the same channel, profile and instructions. The tokens, `slack-user-token` included,
are used as before. The old app lacks the scopes for making channels and inviting; everything
else works without them.

Saved tokens are vault entries: `slack-bot-token`, `slack-app-token` and, in older setups,
`slack-user-token` (used only to learn your own user id). They are read inside the app only, never
shown in Settings, never written to a log and never returned to a Mono or a session.

## Manual test plan

Run these against a real workspace. Nothing here can be covered by unit tests.

0. **Setup.** Go through the six rows with a new workspace app: the configuration token, Allow (does
   Slack accept the `http://localhost` address?), the bot list, a new private channel, the invites
   (does Slack let the app invite Dot?), the five ticks. None of this was run live yet.
1. **Listener.** Settings shows *Now: Connected*. Have a session call
   `slack.send {"channel":"<test channel>","text":"listener test"}`, then reply in that thread
   yourself in Slack. Within a few seconds the session gets a `[Slack]` turn. Restart the app
   while the session is busy and reply again: the message arrives after the restart, once.
2. **Browser send to Dot.** Ardia is running and signed in to Slack. From a Mono, call
   `slack.send {"text":"[test] say hi"}`. Check that the answer has
   `via: "browser"` and `mentioned: true`, that the message shows in Slack as written by you with
   a blue mention, that no tab of yours was touched, and that Dot's reply arrives as a `[Slack]`
   turn in about 30 seconds. Send again and check that the same Slack tab is reused.
3. **Fallback.** Quit Ardia and send again. Check that the answer has `via: "bot"`, `slow: true`
   and a `browserError` that says Ardia is off, that the post starts with `[Mono]`, and that Settings
   lists the watch as posted by the bot. No reply is expected.
4. **Task thread and permission notice.** Ask a Mono "nhờ Dot kiểm tra repo X". Check that the
   root message reads `[Mono <name>] <title>`, then the default instructions, then the task. Send a
   follow-up and check that it lands in the same thread. When Dot replies that it lacks a connector,
   check that a "Dot needs a permission" notification appears.
5. **Two Dots.** Add a second one, set it on one Mono, and check that each Mono's task reaches its own
   Dot, that a reply of one in the other's thread is ignored, and that two profiles keep one tab each.
6. **Signed out.** Sign out of Slack in Ardia and send. The browser step fails with "Sign in to
   Slack", and the fallback posts.

## App manifest

The setup fills this in for you. For doing it all by hand:

```yaml
display_information:
  name: zptah
  description: Lets your zptah Monos and agent sessions talk in Slack.
features:
  bot_user:
    display_name: zptah
    always_online: true
  app_home:
    messages_tab_enabled: true
    messages_tab_read_only_enabled: false
oauth_config:
  scopes:
    bot:
      - chat:write
      - channels:history
      - groups:history
      - im:history
      - im:write
      - users:read
      - app_mentions:read
      - channels:read
      # Only for making a channel and inviting Dot to it from Settings.
      - channels:manage
      - groups:write
      - groups:read
  redirect_urls:
    - http://localhost:47823/slack
settings:
  event_subscriptions:
    bot_events:
      - message.channels
      - message.groups
      - message.im
      - app_mention
  interactivity:
    is_enabled: false
  org_deploy_enabled: false
  socket_mode_enabled: true
  token_rotation_enabled: false
```

## Troubleshooting

| Error | Fix |
|---|---|
| `Add the Slack token to the vault as 'slack-bot-token'` | Add the vault entry with exactly that name. |
| `invalid_auth` / `token_revoked` | Copy a fresh token into the vault entry. |
| `not_in_channel` / `channel_not_found` | Invite the bot to the channel. |
| `missing_scope (needs …)` | Add the scope to the app, then reinstall it. |
| `Port 47823 on this computer is in use` | Close the app that uses it, or paste the bot token instead. |
| *does not answer, maybe out of its daily limit* | Look in ChatGPT whether the Dot still works. Nothing has to be sent again: a late reply still arrives. |
| Settings shows "Reconnecting: …" | The app token is missing or wrong, or Socket Mode is off. |
