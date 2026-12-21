# Slack integration

Monos and agent sessions can post to Slack and get the replies back as a new turn. The main use is
handing work to a ChatGPT **Dot**, which takes work by @mention or DM in Slack and answers in the
thread. It runs through **your own Slack app** in your workspace. Nothing goes through a zptah
server.

## How it works

- `slack.send {channel | user, text, threadTs?, mention?}` posts as your bot and answers
  `{channel, ts, threadTs}`. Give `channel` (an id such as `C0123ABCD`) or `user` (a user id; this
  opens a DM). `mention` is a user id that is put first as an @mention, for example Dot's.
- Every send **watches** its thread, and for a DM also the user. When anyone but your bot writes
  there, the app delivers the message to the session or Mono that sent it, as a new turn starting
  with `[Slack]`. Delivery works the same way as `sessions.send` and completion reports.
- `slack.read_thread {channel, threadTs, sinceTs?}` reads a thread. `slack.list_channels {}` lists
  the channels the bot can see. `slack.wait_reply {channel, threadTs, timeoutSec ≤ 600, sinceTs?}`
  waits for a reply, but it is usually better to let the reply arrive as a turn.
- The listener is a Socket Mode WebSocket that runs while the app runs, so no public URL is needed.
  It reconnects with backoff, acknowledges every envelope, and deduplicates messages by `channel:ts`.
- Watches, the deduplication list and any message not delivered yet (for example, because the
  session was busy) are kept in `slack.json` next to the app's database, so they survive a restart.
  A busy session gets its queued messages once it is idle. The app retries every 15 seconds.
- Watches expire after 14 days. A thread has one owner: whoever posted to it last.

## Setup

1. Go to <https://api.slack.com/apps>, choose **Create New App → From an app manifest**, pick your
   workspace and paste the manifest below.
2. Under **Basic Information → App-Level Tokens**, choose **Generate Token and Scopes**, add the
   scope `connections:write` and copy the `xapp-…` token.
3. Under **Install App**, install the app to the workspace and copy the **Bot User OAuth Token**
   (`xoxb-…`).
4. In zptah, open **Settings → Vault** and add two entries. Use exactly these names:
   - `slack-bot-token`: the `xoxb-…` token
   - `slack-app-token`: the `xapp-…` token
5. Open **Settings → Integrations → Slack** and choose **Test connection**. It shows the bot's
   name. Make sure **Listen for replies** is on.
6. In Slack, invite the bot to each channel it should post in (`/invite @zptah`). For Dot, connect
   Dot to the same Slack workspace in ChatGPT, then find Dot's user id: open its profile and choose
   **⋮ → Copy member ID**. Give that id to your Monos, for example in their playbook:
   `slack.send {"channel":"C…","mention":"U_DOT…","text":"…"}` or `slack.send {"user":"U_DOT…","text":"…"}`.

The tokens are read from the vault inside the app only. They are never shown in Settings, never
written to a log, and never returned to a Mono or a session.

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
