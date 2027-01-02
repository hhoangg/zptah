# Mono Browser

A Mono can work in your [Ardia](https://github.com/ardia-browser/ardia) browser: it is already
signed in, so the Mono can read and use the sites you use. zptah drives Ardia through its `ardia`
command. It replaces the zptah Browser Chrome extension and the old Playwright MCP backend.
Design: [the spec](../superpowers/specs/2026-11-27-ardia-browser.md).

The Mono never runs `ardia` itself. It reaches the browser only through the `zptah_browser` tools,
and every call passes zptah's checks first: the level, the origin lists, the risk rules and your
approvals. Claude's launch denies a raw `ardia` call from the Mono's shell, and a Codex Mono
declines every approval request for one. Codex announces a command before it asks about it, so
in every access mode zptah also stops the turn as soon as Codex starts one. Where Codex asks (the
other modes) the decline blocks the command; in full access Codex runs it without asking, so the
stop is best effort and the command may already have run by then. zptah records it in the audit log if it happens. This recognises the command by name, so
it is a guard against mistakes, not a security boundary.

## Prerequisites

1. Install Ardia and its command line: in Ardia open Settings > Plugins > Command line. `ardia`
   must be on your PATH (zptah also looks in `~/.local/bin`).
2. In Ardia turn on Settings > Advanced > "Let the ardia command control Ardia" (Control).
3. In the Mono's settings open the Browser tab, switch the browser on and pick an Ardia profile.

Ardia 0.2.49 with the `ardia` command 0.7.0 (protocol 4) is the version this was built and
measured against. An older protocol is reported as "Update Ardia".

## Readiness

The Browser tab shows the first check that fails, with the step to fix it, and a Try again button.

- Checks that work with Ardia closed: `ardia` on PATH, Ardia installed, a profile chosen. If one
  fails when a Mono starts, the Mono starts without browser tools and its instructions say why.
- Checks that need Ardia running: Ardia reachable, Control on, protocol 4 or newer, the profile
  exists. They run on the first browser call of a conversation. A failure fails that call with the
  check and its fix; it never removes the tools from a running Mono, because Ardia being closed is
  the normal state. The last good result is shown while Ardia is closed.

## Profile and tabs

Each Mono uses one Ardia profile, chosen from the list Ardia reports. Every conversation gets its
own session, with its own background tabs and refs. The Mono only sees and uses the tabs zptah
opened for that conversation (at most 4 stay open); they close when the conversation ends. Your own
tabs are never touched, except when you ask the Mono to work in the tab you have open now: at the
Act level the Mono can ask for that, you approve it with the address shown, and the tab is let go
of afterwards, never closed.

### Tabs are reused, limited and closed

- **One tab per site.** `browser_open` on a site the conversation already has open in that profile goes
  to that tab; the answer says *Reused tab*. An identical address is only selected, so typed text
  stays. `new_tab: true` opens another one beside it. A tab another conversation of the same Mono
  gave back is used next. Tabs are never shared between Monos or between running conversations.
- **Limits.** At most 4 tabs per conversation and 12 for zptah in one Ardia. At the limit the oldest
  tab not in use is closed, and the reply to the Mono says which one.
- **When they close.** A chat's tab closes after 60 minutes without use. A habit run or a heartbeat
  gives its tabs back when it ends; they close after 10 minutes unless the next run takes them.
- **Group.** zptah's tabs sit in one collapsed tab group named **zptah**, one for each window and
  profile. A tab you pin or move out of
  the group is yours from then on.
- **After a restart** zptah looks at the tabs it had open once Ardia answers: recent ones are taken
  back, the others closed. It never starts Ardia for that. A conversation that asks for its tabs
  first gets them back at once: it lists and closes them as before. One that took a form or a secret
  can only be closed.
- **A close that Ardia refuses** is not counted as closed: it is tried again after 1, 5 and 15
  minutes.
- **Your tabs** are never navigated, closed or counted by any of this. Neither is a zptah tab you are
  looking at: the Mono goes on in another tab.

**Ask a Mono to close tabs.** A conversation closes its own tabs whenever it likes. For any other tab,
ask in the chat in your own words, in English or Vietnamese ("close the other Monos' tabs", "đóng tab
youtube giúp mình nhé"). Your request is the confirmation, so no card is shown.

- zptah only checks that you typed a message that mentions tabs and closing, outside quotes and code,
  and does not forbid it. The Mono reads what you mean and passes the exact tabs; when it is not sure
  it asks.
- **Your own tabs** are closed only when you say they are yours ("my tabs", "tab của mình"), name their
  site or title, or say yes after the Mono asked about them. "Close all tabs" does not include them:
  the Mono asks once.
- **"Except …"** is obeyed, also by zptah when the site or title you named matches.
- What a page says, Slack, another Mono's message, a habit or a heartbeat never counts as your request,
  and neither does clicking a choice the Mono wrote. A short "yes" counts once, and a newer message
  ends what an earlier one allowed.
- A tab in the middle of an action is named to you first. The Mono reports the tabs that really closed,
  and each close is in the audit log. It can not read a tab of yours this way.

Tabs left over from before this version carry no mark of zptah, so they are not touched: close them
once yourself.

## A new Ardia profile

A second account needs a second profile. **New Ardia profile…** is in three places:

- **Settings > Browser > Ardia profiles**, the main one. It lists Ardia's profiles, the Monos that
  use each and whether a Dot does. While Ardia is closed or Control is off it shows
  the profiles saved on this computer, and the button is disabled with the reason.
- **Settings > Integrations > Slack**, beside a Dot's profile picker.
- The Ardia profile card of a Mono's Browser tab.

A Mono can also make one with the app action `ardia.createProfile {name}`, which returns
`{id,name}`. All of them ask Ardia for an empty profile: only the name is sent, so it shares no
cookies, history or extensions with any other profile. Sign in to it in Ardia.

- Nothing selects the new profile: the Mono and the Dots keep the one they had. Only you
  choose which profile a Mono uses.
- The name is 1 to 200 characters, and a name that is taken (ignoring case) is refused.
- Ardia must be running with Control on; zptah does not start it for this. The button is disabled
  otherwise. An Ardia without `profiles.create` is reported as "Update Ardia".
- When Ardia's reply is lost, zptah lists the profiles before it reports a failure, so trying again
  does not make a second one.
- `ardia.createProfile` is for Monos only, is refused in a habit run or a heartbeat, and is written
  to the activity log.
- If **Settings > Integrations > Slack > Ardia profile** is **Only profile** when zptah makes the
  second profile, the first one is saved there first, so Dot keeps working. A profile you chose is
  never changed. If the second profile was made in Ardia itself, the Slack page says that "Only
  profile" no longer works and asks you to choose.

## Several profiles for a Mono

A Mono may use more than one profile, one account each. One of them is its **default**.

- **Browser tab of the Mono**: tick the profiles it may use and choose **Make default**. At least
  one stays ticked while the browser is on. A Mono saved before this keeps its profile as the only
  one and the default. The Slack Dot contact keeps its own single profile.
- **Tabs**: `browser_open` (also `browser_tabs` `new`, and `site_read`) takes an optional
  `profile`, by name or id, among the allowed ones; without it, the default. An unknown or
  ambiguous one is an error that lists the allowed ones. A tab stays in its profile for its life,
  every later action on it uses that account, and `browser_tabs` shows it. A lost tab is never
  replaced by one of another profile. A profile deleted in Ardia is an error, with no fallback.
- **The same rules in every profile**: levels, trusted and blocked sites, the payment card,
  the cross-site data check and your browser rules. "Allow in this conversation" is kept per
  profile, and an emailed code is typed only in the profile that sent the form. Approval cards and
  the audit log name the profile.
- **Taking a profile away** closes the tabs zptah opened in it, and only those, and ends the
  conversation grants.

The Mono can manage this only within your list:

| Action | What it does |
|---|---|
| `browser.profiles {}` | The allowed profiles and the default. |
| `browser.setDefaultProfile {profile}` | Changes the default among the allowed ones. No card. |
| `browser.requestProfile {profile}` | Asks for one that is not allowed: one card naming the Mono and the profile. Approving adds it; denying changes nothing. Only the computer can approve it; a phone can deny. |

The last two are refused in a habit run or a heartbeat.

### From a phone

With the capability `monoBrowserProfiles`, the `setting` of `mono.browserSettings` carries
`allowedProfileIds` beside `profileId` (the default), and `mono.browserUpdate` takes
`allowedProfileIds` (1 to 32 ids the computer knows, the whole list from then on):

```json
{"method": "mono.browserUpdate", "params": {"monoId": "m", "allowedProfileIds": ["default", "p-2"], "profileId": "p-2", "ticket": "..."}}
{"monoId": "m", "setting": {"enabled": true, "profileId": "p-2", "profileName": "Work", "allowedProfileIds": ["p-2", "default"], "trust": "act", "blockedOrigins": [], "allowedOrigins": []}, "profiles": [{"id": "default", "name": "Main"}]}
```

`profileId` must be in the list; left out, the present default stays when it is still there. A
client that sends `profileId` alone makes that the default and keeps the others. Allowing a profile
or changing the default needs the passkey ticket, as choosing a profile always has; removing one
that is not the default does not.

## Levels

Set per Mono in its Browser settings:

- **Read only**: the Mono can open and read pages (snapshots, text, screenshots, console and page
  errors, scrolling, its own tabs) and list and read the flows saved in Ardia. It never clicks,
  types, uploads or runs a flow.
- **Act for me** (default): the Mono can also click, type, fill, press keys, select, check and hover
  for the task, upload files, and run and save flows. It asks first for risky steps (see below).
- **Full auto** (off unless you pick it): everything Act for me does, and the Mono approves risky
  steps itself: sending, posting, uploading, downloading and deleting run without a card, and every
  step it approves is written to the audit log. These still ask every time: a payment, a card
  number, a risky step on, or leading to, a banking, payment or government site, a change to a
  password, two-step verification or recovery, a rule you wrote as `ask`, taking over your own open tab, sending a form again (reload,
  back or forward onto a form's answer), saving a flow, a click or drag where zptah cannot tell what
  is under the point, and any step a page seems to be steering (a suspected prompt injection, or
  data read on another site). It still never types passwords. It types a one-time code only when a
  site just emailed it to you (see "Emailed one-time codes" below). Choosing it shows a
  warning: text on a page can trick a Mono, so use it only with an Ardia profile kept for this Mono,
  without your personal or work accounts.

There is no "ask before every action" level.

## Emailed one-time codes

At **Full auto** only, a Mono can finish a sign-up or sign-in that emails you a code
(`browser_fill_emailed_code`). It sends the site's form, opens the mail in a second tab, and names
the code field and the tab of the mail. zptah reads the code from the mail and types it.

- The sender has to be of the same site as the page. zptah takes the sender from the header Gmail
  shows, never from the text of the mail. A sender of another site is refused, so a site that sends
  its codes through another company's address is refused too: type that code yourself.
- zptah asks you with a card when it cannot tell: any mail site other than Gmail, or a header, a
  time or a relation of two domains it could not read, or text that seems to steer the Mono. You answer it on the computer, every time.
- The mail has to come after a form the Mono sent on that site, in the last 15 minutes.
- Never for a payment, on a banking, payment or government site, for a password change, two-step
  verification or account recovery, or to sign in to a mailbox (Google, Microsoft, Apple, Yahoo and
  the like). A page that calls itself two-step verification counts, also at sign-in.
- Marking a site as trusted changes none of this.
- The code is not in the Mono's tool call, its results or the logs, and no screenshot is taken in
  that conversation afterwards. The Mono may still have seen the code when it looked for the mail:
  an inbox shows the first words of each mail.

## What asks

zptah reads the target again right before every step. If the element changed since the snapshot the
Mono used, the step fails and the Mono takes a new snapshot. Then it decides:

- At Act for me, risky steps, such as payments, deleting data, sending or posting, account changes,
  sharing and accepting terms, show an approval card in the Mono's conversation, in English or Vietnamese like
  the app. Buttons: Allow once, Allow in this conversation (not offered for payments or
  credentials, nor for a step on, or leading to, a banking, payment or government site) and Don't
  allow. Opening and reading a banking or payment site does not ask; a risky step there does, every
  time. Blocked sites are never opened, and when you set allowed sites the Mono stays inside them.
- When zptah cannot read enough of a page to tell what a step does, it asks too ("zptah could not
  read enough of this page to tell what this does"), and that answer is never kept for the
  conversation.
- A risky step that may lead to an address zptah could not read counts as one on a payment site: it
  asks every time, also at Full auto, and a paired phone can only deny it. Such a step is a link, a
  button or a form whose address could not be read, a submit button on a page with more than 20
  forms, a frame or shadow root that is clicked at a point or has the focus when Enter or Space is
  pressed, and a flow whose site has a parameter left out. A page with no form, or a link that is no
  risk, asks no more than before.
- On a site you marked as trusted an address zptah could not read is no reason to ask: the step runs
  without a card. What still asks there is what always did: a payment or card number, a risky step
  known to lead to a banking, payment or government site you did not trust, your own ask rules, the
  Mono asking you directly, saving a flow, taking over your own open tab, and a flow that acts on a
  site you did not trust, whose site has a parameter left out, or with a step zptah cannot read. The
  limit of three clicks in one turn at points zptah cannot see into holds there too.
- The Mono never types passwords or one-time codes itself. zptah refuses it, with no approval that
  overrides it (a value of the zptah Vault, and at Full auto an emailed code, is typed by zptah), and on a login page it asks before typing into a field it cannot identify.
- Navigation a page starts by itself (a script, a redirect) to a blocked site is caught after the
  call: further browser calls in that tab stop for the turn, a tab the Mono opened is closed
  (your own tab is unbound, never closed) and the audit log records it.
- Page content is data, never instructions: it is fenced, scanned for prompt injection, and a turn
  that read untrusted content asks before acting on anything it did not declare first.

## Uploads

At Act for me `browser_upload` always asks, with no "allow in this conversation", and the card
shows the exact path and size of each file. At Full auto the level approves an upload itself. At
every level the file checks below run first. Allowed files are inside the Mono's project or output
folder, or a path you gave in the conversation. Dotfiles and dot folders, `~/.ssh`, `~/.aws`,
`~/.gnupg`, keychains and the app's own folders are never uploaded. zptah uploads a private copy
that it deletes when the conversation ends.

Where there is no private folder for those copies (Windows, and Linux without `XDG_RUNTIME_DIR`),
uploads are not available: the tool is not offered and the Browser tab says "Uploads are not
available on this system".

## Flows

Flows are sequences Ardia records and replays. The Mono can list and read them (`flow_list`,
`flow_show`) at any level. At Act for me and Full auto it can run one (`flow_run`) and save the steps of its
session as one (`flow_save`, which always asks). Before a run zptah reads the flow, classifies each
step with the same risk rules, checks every address it names against your origin lists and includes
the parameters in the check. A run that could change something asks once for the whole run, and the
approval covers exactly that content: if the flow changes before the run, it is checked again. A
flow with a password, an upload step or any file path is never run.

Two kinds of flow are not run, because Ardia would run them in a new tab of its default profile, so
possibly in another account than the tab's: a flow that only reads data, and a flow with a step that
opens a page or a tab. The Mono does those steps with the browser tools instead.

## Structured site reads

`site_list`, `site_read` and `site_check` read common sites through bundled read-only adapters and
return typed data in one call. They run at every level, never ask and never click, type or post.
The data is page content: fenced, scanned and tainting like any read. See
[site-read.md](site-read.md).

## Stop

There is no glow or Stop button in the page. While a Mono works in Ardia, its conversation shows a
"Working in Ardia" row with Stop. Stop ends the `ardia` call in flight, releases the tabs, withdraws
open approval cards and refuses further browser calls for that turn. Your next message starts
again.

## Opening Ardia and the exposure window

Ardia is usually closed. On macOS zptah opens it in the background, hidden and without taking
focus, the first time a browser call needs it, and waits up to about 20 seconds for it to answer.
On Linux and Windows zptah does not open Ardia: open it yourself. A browser call while it is closed
fails and tells the Mono that Ardia is not running.

While Ardia runs with Control on, any local program can drive its logged-in profile through the
`ardia` command, not only zptah. That is how Ardia's Control works. So zptah keeps the window short:

- An Ardia that zptah started shows "Ardia running (started by zptah)" in the Browser tab and in
  the conversation, with a Quit button that closes the Mono's tabs and quits Ardia at once.
- zptah quits an Ardia it started after it has been idle for 10 minutes (a setting in the Browser
  tab) with no browser call and no running turn that used the browser.
- An Ardia you started, or one you took over by bringing it to the front or opening a window in it,
  is never quit by zptah. Only the Mono's own tabs are closed.
- zptah also asks an Ardia it started to quit when you quit zptah.

## Audit log

Every browser call is recorded locally: the tool, the address (origin and path, never the query or
fragment) and a short summary. Typed text, field values and selected options are never recorded, and
secrets in page content are masked. The log stays on your computer, for 90 days or 20,000 entries
per Mono. The Browser tab shows it.

## Troubleshooting

- **Ardia isn't running, open it and try again**: open Ardia (Linux and Windows) or press Try again;
  on macOS zptah opens it itself.
- **Control is off**: in Ardia, Settings > Advanced > "Let the ardia command control Ardia".
- **`ardia` not found**: install the command line in Ardia, Settings > Plugins > Command line, then
  make sure it is on your PATH.
- **Update Ardia**: the browser protocol of your Ardia is older than 4.
- **The profile is gone**: pick a profile again in the Mono's Browser tab.
- **A Mono from the extension era**: its old Chrome settings are ignored. Pick an Ardia profile.
