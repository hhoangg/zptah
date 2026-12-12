# Structured site reads (`site_read`)

A Mono with the browser can read common sites in one call that returns typed data, instead of
opening a page, taking a snapshot, scrolling and taking another. The reads are read-only: they
never click, type, post or send anything but a GET request. They run at every browser level,
Read only included, and never show an approval card.

This is phase 2 of the design in `.local/research/design-site-read-vault.md` (the parts that need no
change to Ardia). Network capture, the login vault, structured writes and third-party readers
such as r.jina.ai are not part of it.

## Tools

| Tool | What it does |
|---|---|
| `site_list {site?}` | The commands, their arguments, fields, limits, channels and whether they need a login. Adapters that were refused are listed with the reason. |
| `site_read {command, args?, limit?, fields?, format?}` | One read. `command` is `<site>.<verb>` from `site_list`. `limit` is 1 to 100 (default per command), `fields` keeps only those fields, `format` is `json` (default), `markdown` or `csv`. |
| `site_check {command}` | Runs the command on the known public page it is tested with and says whether the result still has the expected shape (count and required fields). It returns no data. |

## The reply

Every `site_read` answers with the same envelope. `format` changes only how `data` is rendered.

```jsonc
{
  "ok": true,
  "command": "hn.top",
  "adapter": { "version": "1.0.0", "hash": "sha256:…", "source": "bundled" },
  "channel": "public",              // or "browser"
  "data": [ … ],                    // a string for markdown and csv
  "meta": { "count": 20, "truncated": true, "url": "https://…", "elapsed_ms": 820,
            "tainted_origin": "hn.algolia.com" },
  "error": null
}
```

A failed read has `ok: false`, `data: null` and `error: {code, message, retry_after_s?}`. Codes:

| Code | Meaning |
|---|---|
| `invalid_args` | Unknown command, argument or field, or a value of the wrong form. |
| `blocked_origin` | The address is on the Mono's blocked list, or not on its allowed list. |
| `refused` | zptah will not run it: the adapter's hash is not the one in the build, the flow check found a risky step, the arguments carry text read on another site, or a redirect left the adapter's sites. |
| `login_required`, `waf`, `rate_limited` | The site wants a login, blocked the read, or is limiting reads (`retry_after_s` when the site said). |
| `not_found` | The page or item does not exist. |
| `changed` | The reply no longer has the shape the adapter expects (or the page has no results). |
| `timeout`, `unavailable` | The channel did not answer in time, or cannot run here (a tool is not installed, Ardia is not reachable). |
| `disabled` | The user turned this read off in Settings > Site adapters (the Mono's site reads, the adapter, or its public channel). Nothing was fetched. Use `browser_open` and `browser_read` instead; do not ask the user to turn it on. |

On `changed`, `login_required`, `waf`, `rate_limited` or `unavailable` the Mono falls back to
`browser_open` and `browser_read`.

Results are capped: at most the call's `limit` items, and at most about 32 KB of rendered data
(about 8k tokens). `meta.truncated` says when something was cut.

## Adapters

An adapter is a TOML file bundled into the app under
`crates/monocode-core/src/mono/browser/sites/adapters/<site>/<verb>.toml`. There are no user or
downloaded adapters. Each file's SHA-256 is listed in `sites/manifest.json`; an adapter whose
hash differs is refused and shown as refused in `site_list`. A test fails until the manifest is
updated, and prints the new one.

```toml
schema = 1
command = "hn.top"                 # <site>.<verb>; the file is adapters/hn/top.toml
version = "1.0.0"
summary = "Stories on the Hacker News front page"
origins = ["hn.algolia.com"]       # every host the adapter may reach, exactly
login = "none"                     # none | optional | required
channel = ["public"]               # public, browser, or both (tried in order)
required = ["title"]               # most items missing one of these means `changed`

[limit]
default = 20
max = 50

[args.query]                       # every argument is typed and pattern-checked
type = "string"                    # string | url | int
pattern = '[^\x00-\x1f]{1,200}'    # the whole value must match
required = true                    # default true; `default = "…"` fills a missing one

[public]
kind = "http"                      # http | github | ytdlp
url = "https://hn.algolia.com/api/v1/search?tags=front_page&hitsPerPage={limit}"
select = "$.hits[*]"               # JSON path of the items
map = { score = "$.points" }       # field = JSON path inside one item

[browser]                          # the conversation's own tab
open = "https://news.ycombinator.com/"
read = "snapshot"                  # snapshot | text
selector = "#hnmain"               # optional CSS selector of the part to read
pattern = '…(?P<title>…)…'         # regex: every match is an item, every named group a field

[fields]                           # the output; anything else is dropped
title = "string"                   # string | text | int | float | bool | url | datetime | list
score = "int"

[detect]
login_required = { text = ["Log in to continue"] }
waf = { status = [403], text = ["unusual traffic"] }

[check]                            # what site_check runs
args = {}
min_count = 10
required = ["title", "score"]
```

What the loader refuses (the adapter is not loaded):

- Any key it does not know, so a `click`, `fill`, `type`, `press`, `eval`, `script`, `headers`,
  `method` or `cookies` key never loads. There is no way to write a non-GET request.
- An origin that is not a plain host name (no scheme, port, path or wildcard), or is a bank,
  broker, wallet, crypto or government site from `risk-sites.json`.
- An address template whose host is templated or not one of the origins, or that is not https.
  The only exception is a template that starts with a `url` argument; that argument must then be
  an https address on one of the origins.
- An argument with a bad pattern, a field, map entry, regex group or check field that `[fields]`
  does not declare, a channel without its section, and a version that is not semver.

Argument values are checked before anything runs: the type, the pattern, at most 300
characters, no control characters, never starting with `-`. They are percent-encoded into
addresses, except a `url` argument (already checked) and an argument marked `raw_slash`
(`owner/repo`), which keeps `/` and refuses `.` and `..` segments.

## Public channels

Some sites can be read without a browser and without any login. These commands use the public
channel:

| Command | Backend | Arguments |
|---|---|---|
| `github.issue`, `github.pr` | GitHub's REST API, anonymously (`api.github.com`) | `repo` (`owner/name`), `number` |
| `github.repo` | the same | `repo` |
| `hn.top`, `hn.search` | Algolia's public Hacker News API (`hn.algolia.com`) | `query` for search |
| `hn.item`, `hn.comments` | the same | `id` |
| `arxiv.search` | arXiv's export API (Atom, `export.arxiv.org`) | `query` |
| `youtube.video`, `youtube.transcript` | `yt-dlp`, metadata or subtitles, never a download | `id`, `lang` for the transcript (default `en`) |

Rules of the public channel:

- HTTP: GET over https only, to the adapter's hosts only. The client does not follow redirects.
  zptah checks each redirect against the adapter's hosts (https, no user info, no other port) and
  follows at most 3. A read takes at most 15 seconds and 10 MB. No cookie, token or header of the
  user's is sent, so a request to a link-local or internal address is never made: those are not
  the hosts of any adapter.
- GitHub: always the anonymous REST API over the same HTTP path as the other sites, on every
  platform. zptah never runs `gh` for a read and never reads gh's config folder, its keyring, a
  `GH_TOKEN` or any other credential of the user's, so a read sees what any visitor sees: public
  repositories, never a private or organisation-only one (those answer "not found"). GitHub
  limits anonymous reads to 60 requests an hour per address; a "not found" or a rate limit is the
  answer and is not retried with a login. A site read that needs the user's GitHub login would be
  a login read behind the same approval as other credentialed reads, which this build does not
  have.
- `yt-dlp`: zptah runs only the pinned version (2026.08.19, `YTDLP_VERSION` in
  `sites/channels.rs`) and never installs it. When it is missing, or another version, the read is
  `unavailable` and says how the user can install the pinned one (for example
  `pipx install yt-dlp==2026.08.19`). It runs with `--ignore-config --no-exec --skip-download
  --no-playlist`, an empty environment and a fresh temporary folder as home and working
  directory, which is deleted afterwards. A transcript comes back as passages of about 400
  characters with their start and end times.

## Browser adapters

Some reads have no public API. These commands open the page in the conversation's own Ardia tab
and read its accessibility snapshot, using only the existing `open` and `snapshot` commands:

| Command | Page | Arguments |
|---|---|---|
| `github.trending` | `github.com/trending` (name, description, stars today) | `since`: daily, weekly or monthly |
| `hn.front` | `news.ycombinator.com/news`, ranked as on the site (rank, title, points) | none |
| `youtube.search` | `www.youtube.com/results` (title, channel, views) | `query` |

Each adapter's regex runs over the snapshot text. The snapshot shapes in the fixtures are written
from Ardia's snapshot format, but they are not yet measured against a real Ardia on these sites.
`site_check` confirms them, and a page that no longer matches answers `changed`, so the Mono falls
back to `browser_snapshot`. A consent or bot page (YouTube's "Before you continue", GitHub's abuse
detection) answers `waf`. Logged-in sites (X, LinkedIn, Facebook) come after the login vault.

## Settings

Settings > Site adapters (next to Browser, in a Mono's settings) controls the reads. Everything is
on until the user turns it off, as `site_read` was before the page existed. The design note's
"default off" rollout is not used: the reads already ship on.

| Setting | Effect |
|---|---|
| Structured site reads (per Mono) | Off: every `site_read` and `site_check` of that Mono answers `disabled`, `site_list` marks every command `enabled: false`, and the Mono's prompt says to use the browser tools. |
| An adapter's switch | Off: that command answers `disabled`. |
| A public channel's switch (GitHub, YouTube with `yt-dlp`, Hacker News, arXiv) | Off: the public channel of every adapter of that site answers `disabled`. An adapter that also has a browser channel still reads through it. |
| An adapter's defaults | The items per read and any argument with a default (for example the subtitle language). A value the Mono names in the call wins. They are checked against the adapter when saved. |

A switch is saved for this Mono (in its browser setting, which is part of the roster and syncs with
it) or for all Monos (the `browser-site-rules` setting of this computer). A choice made for a Mono
wins over the one for all Monos. The gate reads both on every call, so a change applies to a turn
that is already running. The page is desktop only.

The page also shows the health of every adapter: the last result (`ok`, `changed` or `unavailable`)
and when it happened, from the last `site_read` or `site_check` of any Mono and from the Check
button. Check runs the adapter's `[check]` on its public channel without a Mono; an adapter that
reads a page in a browser tab has no standalone check and is checked when a Mono runs `site_check`.
Health is kept in memory and starts empty with the app. The YouTube channel shows which `yt-dlp` is there against the pinned version.

Adapters the user adds and adapters a Mono proposes for approval do not exist in this build, so the
page has no section for them yet.

## How a read is checked

1. The command must be in the registry and its hash in the manifest.
2. The arguments are checked against the adapter.
3. Each channel's address must be on the adapter's origins and pass the Mono's blocked and allowed
   lists.
4. The read is compiled to the steps of an Ardia data flow (open the address, then `read` or
   `snapshot`) and judged by the same flow classifier as `flow_run`. A bundled read must come out
   with no risk at all. If it does not, it is refused, never turned into a card, and an
   `adapter bug` audit row is written. Arguments that carry text read on another site are refused
   too, because a read at Read only cannot ask.
5. The browser channel runs in the conversation's own tab, never in the user's own tab, with the
   usual checks after the call. The page it ends on must be on the adapter's origins.
6. A reply that ends on another host after a redirect, or on a blocked one, is not read.

## The data is untrusted

Every string field is cleaned like page text: invisible and bidi characters are removed, and
secrets, card numbers and credential parameters of addresses are masked. Numbers, flags and links
are kept only when they parse as their type, so free text cannot hide in a number. The whole reply
is fenced with a fresh nonce, scanned for prompt injection and taints the turn by the site the data
came from (the API host for a public read). After an injection is found, every act left in the
turn asks the user. The words of the data are remembered, so carrying them to another site asks
like any other read.

## Audit

One row per call (tool `site_read` or `site_check`): the command, the first 12 hex digits of the
adapter hash, the item count and the error code. No data is stored.

## Tests

The tests run on Linux with no network. Every bundled adapter must load, be listed in
`sites/bundled.rs`, match the manifest, extract the items of its fixture in
`sites/fixtures/<site>/<verb>/` (`reply.json`, `reply.xml`, `reply.vtt` or `page.txt`, plus
`meta.json` and `expected.json`) and pass its own `[check]` on them. The gate tests cover the
level, origins, the manifest, the classifier refusal, taint, fencing, the injection warning, the
user's tab and the audit row.
