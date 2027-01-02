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
  Dot's events can carry only its bot id, so the bot id is learned from a browser send to Dot and
  is trusted only for the Dot user id it was learned for. Changing Dot, or a send that falls back
  to the bot, does not learn it: send once through the browser to the new Dot.
- **Slow fallback:** Dot has a recurring task that runs every 30 minutes (the minimum). It reads the
  Dot channel and answers new messages that start with `[Mono`, from the owner or the zptah bot,
  in their thread. In the measured case the reply came 342 seconds after a post made just before a
  run.

## Dot contact, one thread per task

- **Settings → Integrations → Slack → Dot contact** sets three things: Dot's user id, its default
  channel, and the **Default instructions** added to every task. The instructions start empty;
  type your own. Only Settings changes these: `slack.config` is read-only for Monos and sessions.
- Every Mono's tool description says who Dot is: the owner's ChatGPT agent in Slack, used mainly
  for coding work like a subagent (it has GitHub connected). So "nhờ Dot …" or "ask Dot to …" is
  enough, even for a new Mono.
- **One thread per task**, not per Mono. A new task (`slack.send` with no `threadTs`) starts its
  own thread. The root message is `[Mono <Mono name or session title>] <title>` (`title`, else the
  task's first line), a blank line, the default instructions (when set), a blank line, then the
  task. A `[Mono …]` tag the caller put in front of the title or task is dropped, so it never
  appears twice. Follow-ups for that task go in
  its thread (`threadTs`), and each thread has its own watch.
- When Dot's reply mentions a permission, connector, access, authorize or "quyền", the owner also
  gets a desktop notification so they can grant it.

## How it works

- `slack.send {channel | user, text, title?, threadTs?, mention?}` answers `{channel, ts, threadTs, via}`.
  Give `channel` (an id such as `C0123ABCD`) or `user` (a user id; this opens a DM).
  - **To anyone but Dot**, the bot posts the message (`via: "bot"`). `mention` puts an @mention
    first.
  - **To Dot** (`mention` or `user` equal to the Dot user id set in Settings), the app types
    the message **as you** in your Slack web session in the Ardia browser. It goes through zptah's
    own Ardia layer, never the `ardia` CLI by hand, and works like this:
    1. It opens a tab of its own in your Ardia profile, or reuses the one it opened before. It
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

    Each step has a 15-second timeout. A DM to Dot goes to `dotChannel` instead, because a bot
    cannot DM Dot. **Your identity is used only for Dot, only in `dotChannel`:** a send to Dot that
    names any other channel is refused, and a post in Dot's channel without Dot's mention is the
    bot's.
  - **When the browser send fails** (Ardia off, signed out of Slack, no message box), the bot posts
    `[Mono] <@Dot> text` instead (a task root keeps its own `[Mono <caller>]` tag, with the mention
    after it). The answer has `via: "bot"`, `slow: true` and `browserError`, and
    the watch is marked *slow: waits for Dot's 30-min task* for 35 minutes. The session should
    expect the reply within about 35 minutes and must not resend. If the message was sent but
    could not be found with the API, nothing is posted a second time and the call answers an error.
- `slack.config {}` answers Dot's user id, its channel, the Ardia profile where you are signed in
  to Slack (a name or id; empty: Ardia's only profile) and the default instructions. It takes no fields: only
  **Settings → Integrations → Slack** writes them.
- Every send **watches** its thread, and for a DM also the user. Only **Dot and you** can drive a
  watched thread: a message from anyone else (a colleague, a Slack Connect guest) or from any bot
  other than Dot (Dot is a Slack app, so its posts carry a `bot_id`; its learned bot id counts only
  for the Dot id it was learned for) is ignored. Dot's or your message is delivered to the session or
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
- The listener is a Socket Mode WebSocket that runs while the app runs, so no public URL is needed.
  It reconnects with backoff, acknowledges every envelope and deduplicates messages by
  `channel:ts`. Watches, the deduplication list and any message not delivered yet are kept in
  `slack.json` next to the app's database, so they survive a restart. A busy session gets its
  queued messages once it is idle (retried every 15 seconds). Watches expire after 14 days.

## Setup

1. Go to <https://api.slack.com/apps>, choose **Create New App → From an app manifest**, pick your
   workspace and paste the manifest below.
2. Under **Basic Information → App-Level Tokens**, choose **Generate Token and Scopes**, add the
   scope `connections:write` and copy the `xapp-…` token.
3. Under **Install App**, install the app and copy the **Bot User OAuth Token** (`xoxb-…`). Also
   copy a **User OAuth Token** (`xoxp-…`). The app only uses it to learn your own user id
   (`auth.test`).
4. In zptah, open **Settings → Vault** and add these entries, with exactly these names:
   `slack-bot-token` (`xoxb-…`), `slack-app-token` (`xapp-…`) and `slack-user-token` (`xoxp-…`).
5. Open **Settings → Integrations → Slack**, choose **Test connection**, and keep **Listen for
   replies** on. The line it shows names the bot, the owner (the user token's identity, or why it
   is unknown: then owner replies are dropped) and Dot's Ardia profile. The owner is read again
   when the listener connects, when you change or remove `slack-user-token` in the Vault, and by
   Test connection.
6. Invite the bot to the Dot channel (`/invite @zptah`).
7. In Ardia, sign in to Slack at `app.slack.com` in the profile Monos use.
8. In **Settings → Integrations → Slack → Dot contact**, set Dot's user id, Dot's channel and the
   **Ardia profile**. Pick one of Ardia's profiles, or **Only profile**, which is an error when
   Ardia has several (messages for Dot are then sent by the bot, and the page says so). Before zptah
   makes a second profile it saves the first one here in place of **Only profile**. A saved name or id that Ardia does not list (it is closed, or the value is
   old) stays shown and is left as it is unless you pick another. **New Ardia profile…** beside the
   picker makes one without selecting it. Dot's id comes from its Slack profile (**⋮ → Copy member ID**).
9. For the slow fallback, give Dot a recurring task (every 30 minutes) that reads the Dot channel
   and answers new messages starting with `[Mono` from you or the zptah bot, in their thread.

The tokens are read from the vault inside the app only. They are never shown in Settings, never
written to a log and never returned to a Mono or a session.

## Manual test plan

Run these against a real workspace. Nothing here can be covered by unit tests.

1. **Listener.** Settings shows *Now: Connected*. Have a session call
   `slack.send {"channel":"<test channel>","text":"listener test"}`, then reply in that thread
   yourself in Slack. Within a few seconds the session gets a `[Slack]` turn. Restart the app
   while the session is busy and reply again: the message arrives after the restart, once.
2. **Browser send to Dot.** Ardia is running and signed in to Slack. From a Mono, call
   `slack.send {"mention":"<Dot id>","text":"[test] say hi"}`. Check that the answer has
   `via: "browser"` and `mentioned: true`, that the message shows in Slack as written by you with
   a blue mention, that no tab of yours was touched, and that Dot's reply arrives as a `[Slack]`
   turn in about 30 seconds. Send again and check that the same Slack tab is reused.
3. **Fallback.** Quit Ardia and send again. Check that the answer has `via: "bot"`, `slow: true`
   and a `browserError` that says Ardia is off, that the post starts with `[Mono]`, that Settings
   lists the watch as *slow*, and that Dot's reply arrives on its next 30-minute run.
4. **Task thread and permission notice.** Ask a Mono "nhờ Dot kiểm tra repo X". Check that the
   root message reads `[Mono <name>] <title>`, then the default instructions, then the task. Send a
   follow-up and check that it lands in the same thread. When Dot replies that it lacks a connector,
   check that a "Dot needs a permission" notification appears.
5. **Signed out.** Sign out of Slack in Ardia and send. The browser step fails with "Sign in to
   Slack", and the fallback posts.

## App manifest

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
    user:
      # Only so the app gets a user token to learn your own user id (auth.test).
      - users:read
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

`slack.list_channels` lists only public channels and the private channels the bot is in. To list
other private channels, add `groups:read`. The scopes above are enough for everything else.

## Troubleshooting

| Error | Fix |
|---|---|
| `Add the Slack token to the vault as 'slack-bot-token'` | Add the vault entry with exactly that name. |
| `invalid_auth` / `token_revoked` | Copy a fresh token into the vault entry. |
| `not_in_channel` / `channel_not_found` | Invite the bot to the channel. |
| `missing_scope (needs …)` | Add the scope to the app, then reinstall it. |
| Settings shows "Reconnecting: …" | The app token is missing or wrong, or Socket Mode is off. |
