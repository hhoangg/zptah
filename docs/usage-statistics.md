# Usage statistics

Anonymous counts of which features people, and their Monos, use, so the maintainers know where to
take the app. The code is `crates/monocode-core/src/usage_stats.rs`.

## Rules

- **Off until the user agrees.** One question, shown until answered and never after: "Share
  anonymous usage" or "Not now". Settings > Privacy has the same switch and "See what is sent".
- **Off means no request at all**, and the local counts and the install id are deleted. A
  request already on its way when you turn it off cannot be recalled.
- **`DO_NOT_TRACK`** set to anything but empty, `0` or `false` turns it off. An app opened from the
  Dock does not get the shell's environment, so set it where the app can see it.
- **Inactive** without a project key and host in the build, in a development build, and on
  development data. Then nothing is counted, nothing is sent and the question is not shown.
- **Never sent:** message text, prompts, file names or paths, project, repository, branch, Mono or
  account names, emails, URLs, hosts, error text, or ids of sessions. Every property is an enum, a
  range or a name from a fixed table, so free text cannot be put into an event.
- **Nothing is recorded from the browser code path** (the promise of section 6.6 of the
  [browser extension design](superpowers/specs/2026-11-25-zptah-browser-extension.md)). Browser
  tools and Vault actions are not in the table of counted actions, and the Site adapters, Trusted
  sites and Vault settings pages are not counted.

## What is sent

Uses are counted on the computer. After a day ends, each different (event, properties, actor) of
that day is sent as **one** event with a range of how often it happened. Counts wait at most 14
days, at most 100 different ones a day. The batch goes over HTTPS to `<host>/batch/` once, with a
5 second timeout; if that fails it is dropped. Each event carries the day only (noon UTC).

On every event: `distinct_id` (a random id made for this, not derived from the machine, new after
turning it off and on), `actor` (`person` or `mono`), `count` (`1`, `2-5`, `6-20`, `21-100`,
`101+`), `app_version` (the version that counted it), `os`, `arch`, `surface` (`desktop`; web and iPhone later),
`$process_person_profile: false`, `$ip: null`, `$geoip_disable: true`.

| Event | Properties | Counted when | Question it answers |
| --- | --- | --- | --- |
| `app_opened` | | The app starts or comes to the front (a daily yes, not a count) | How many installs are active, and how often? |
| `session_started` | `harness` (the agent), `place` (`local`, `worktree`, `codespace`, `sandbox`, `machine`) | A person sends the first message of a session, or a Mono starts one (`actor: mono`). Workflow steps and sessions started from a phone's cloud start are not counted | Which agents and which places to invest in? Do Monos do real work? |
| `mono_created` | | A Mono is created | Do people try Monos? |
| `mono_message` | | A message from the user (`person`) or from another Mono (`mono`) is queued for a Mono | Are Monos used after the first day, and do they talk to each other? |
| `habit_run` | | A habit runs (`actor: mono`, also when a person presses Run now) | Are habits used? |
| `workflow_run` | `trigger` (`manual`, `schedule`, `event`, `mono`) | A workflow run starts (`actor: mono` only when a Mono started it) | Are workflows used, and what starts them? |
| `app_action` | `action` (the fixed table `ACTIONS`) | A Mono or the Chief calls an app action | Which of the app's tools do Monos use? |
| `slash_command` | `command` (built-in commands only) | A built-in command is chosen from the `/` menu | Which commands earn their place? |
| `settings_opened` | `page` (page id) | A Settings page is opened | Which settings do people look for? |
| `terminal_opened` | | A new terminal opens | Is the built-in terminal used? |
| `git_action` | `kind` (`commit`, `push`, `pull_request`) | The changes panel does it (Sync counts as a push), or the composer's git button asks the agent to | Are the git and pull request features used? |
| `feature_on` | `feature` (`slack`, `dot`, `phone`) | Once a day while it is set up | How many connect Slack, Dot or a phone? |
| `update_installed` | | A different version runs than the last one | Do people update? |

Not covered, on purpose or for now: any browser use by a Mono (it could only be seen from the
browser path); git actions from a phone; the web app and iPhone as surfaces of their own; commands typed out without the
menu.

### Volume

An active install sends one event per different thing it did in a day: an estimate of 10 to 30 on
a working day, so **about 200 to 700 events per user per month** (the ceiling is 100 a day). The
free plan's 1,000,000 events a month is then roughly 1,500 to 5,000 monthly active users. This is
an estimate from the event list, not a measurement.

## Guide for the maintainer

### Create the project

1. Create a PostHog Cloud account and one project. Pick the region (US or EU) first: it cannot be
   changed later. The free plan needs no card. Check its current limits when you sign up.
2. In the project settings:
   - turn **Discard client IP data** on (the events also send `$ip: null`);
   - leave person profiles unused: the events are anonymous (`$process_person_profile: false`);
   - set no billing limit above the free tier, so the project can never cost money.
3. Copy the project API key (`phc_...`). It can only write events, but do not commit it.

### Put the key in the build

The build reads two variables; both are needed, and the host must start with `https://`:

- `ZPTAH_POSTHOG_KEY`: the project API key.
- `ZPTAH_POSTHOG_HOST`: `https://us.i.posthog.com` or `https://eu.i.posthog.com`.

Linux and Windows packages: add both as **repository variables** (Settings > Secrets and variables
> Actions > Variables); `native-release-monoptah.yml` passes them to the build. The macOS app is
built on the maintainer's Mac: export both in the shell that runs `npm run native:release:mac`.
Then name PostHog's region on the privacy page if you want it stated there.

Without the variables a release behaves as before: no question, no request.

### Dashboards to build

1. **Active installs:** unique `distinct_id` of `app_opened`, daily and weekly, and weekly
   retention on the same event. Break down by `app_version` and `os`.
2. **Sessions:** unique users of `session_started` by `harness` and by `place`, split by `actor`.
3. **Monos:** funnel `app_opened` > `mono_created` > `mono_message` (actor `person`) in week 2.
4. **Automation:** unique users of `habit_run`, `workflow_run` (by `trigger`), and `session_started`
   with `actor: mono`.
5. **What Monos do:** unique users of `app_action` by `action`.
6. **Surfaces and extras:** unique users of `settings_opened` by `page`, `slash_command` by
   `command`, `git_action` by `kind`, `terminal_opened`, and `feature_on` by `feature`.

Count **unique users** rather than total events: one event stands for a day of use, and `count` is
a range.
