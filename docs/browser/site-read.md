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
| `disabled` | The user turned this read off in Settings > Browser > Site adapters (the Mono's site reads, the adapter, or its public channel). Nothing was fetched. Use `browser_open` and `browser_read` instead; do not ask the user to turn it on. |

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
default_enabled = true             # false: ships off until the user turns it on (a login read must)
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
kind = "http"                      # http | github (anonymous) | ytdlp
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
- A read that needs a login (`login` is `optional` or `required`) that is not browser-only or that
  does not say `default_enabled = false`: such reads run only in the Mono's own Ardia tab, with
  the login the user already has there, and ship off.
- An argument with a bad pattern, a field, map entry, regex group or check field that `[fields]`
  does not declare, a channel without its section, and a version that is not semver.

A read of a list only its owner can open (saved, upvoted, bookmarks, connections) has no
`[check]` that names a fixed account, and a read of one post or job by id has none with a
placeholder id: no live page passes such a check for another user, and a failed check is stored in
the shared Health, so a sound adapter would show as broken. `site_check` then answers "has no
check page", and the fixture's `meta.json` carries the args (`"args": {...}`) its fixture test
uses. A test enforces it.

The Site adapters page shows a "Private: ..." line under the eight reads of lists that belong to
the user (`linkedin.connections`, `instagram.saved`, `reddit.saved`, `reddit.upvoted`,
`twitter.bookmarks`, `youtube.history`, `youtube.watch_later`, `youtube.subscriptions`): they
return what the user kept for themselves, and nobody else can see it. `gmail.search` and
`gmail.thread` carry an "Untrusted content: ..." line instead, because mail bodies can carry
instructions from whoever sent them. Reads of other people's public pages (`twitter.followers` and
`twitter.following` of a public handle, `linkedin.people_search`) also put third-party data into
the context, but that data is what anyone signed in can open, so they carry the general "needs
your login, off until you turn it on" row and no extra warning. `read_warning` in
`sites/rules.rs` is the list.

Argument values are checked before anything runs: the type, the pattern, at most 300
characters, no control characters, never starting with `-`. They are percent-encoded into
addresses, except a `url` argument (already checked) and an argument marked `raw_slash`
(`owner/repo`), which keeps `/` and refuses `.` and `..` segments.

## Public channels

Some sites can be read without a browser and without any login. These commands use the public
channel:

| Command | Backend | Arguments |
|---|---|---|
| `github.issue`, `github.pr` | GitHub's anonymous REST API (`api.github.com`), never your `gh` login | `repo` (`owner/name`), `number` |
| `github.repo` | the same | `repo` |
| `hn.top`, `hn.search` | Algolia's public Hacker News API (`hn.algolia.com`) | `query` for search |
| `hn.item`, `hn.comments` | the same | `id` |
| `arxiv.search` | arXiv's export API (Atom, `export.arxiv.org`) | `query` |
| `youtube.video`, `youtube.transcript` | `yt-dlp`, metadata or subtitles, never a download | `id`, `lang` for the transcript (default `en`) |
| `reddit.subreddit` | Reddit's public listing JSON (`www.reddit.com/r/<name>/<sort>.json`) | `name`, `sort` (default `hot`), `time` (default `all`, for `top`) |
| `reddit.thread` | Reddit's public thread JSON (`www.reddit.com/comments/<id>.json`): the post, then top-level comments | `id`, `sort` (default `confidence`) |
| `wikipedia.summary` | Wikipedia's REST summary (`en.wikipedia.org/api/rest_v1`) | `title` |
| `wikipedia.search` | the MediaWiki action API (`en.wikipedia.org/w/api.php`), with a short intro per hit | `query` |
| `stackoverflow.search` | the Stack Exchange API (`api.stackexchange.com`, site `stackoverflow`) | `query` |
| `stackoverflow.question` | the same, with a filter that adds the Markdown body | `id` |
| `stackoverflow.answers` | the same, best voted first (`accepted` marks the accepted one) | `id` |
| `npm.package` | the npm registry's latest manifest (`registry.npmjs.org/<name>/latest`) | `name` (`react`, `@types/node`) |
| `pypi.package` | PyPI's JSON API (`pypi.org/pypi/<name>/json`) | `name` |
| `crates.package` | the crates.io API (`crates.io/api/v1/crates/<name>`) | `name` |
| `lobsters.front` | `lobste.rs/hottest.json` | none |
| `devto.tag`, `devto.article` | the DEV (Forem) API (`dev.to/api/articles`): the latest articles of a tag, one article with its Markdown body | `tag`, `id` |
| `bluesky.profile` | the public AppView (`public.api.bsky.app`) | `handle` (handle or `did:...`) |
| `bluesky.search` | the AppView's `searchPosts` (`api.bsky.app`) | `query`, `sort` (`top` or `latest`, default `top`) |
| `v2ex.hot`, `v2ex.topic` | V2EX's JSON API (`www.v2ex.com/api/topics`) | `id` for the topic |
| `wikidata.search`, `wikidata.entity` | Wikidata (`wbsearchentities`, `Special:EntityData/<id>.json`) | `query` and `language` (default `en`), `id` (`Q42`) |
| `dictionary.search` | the Free Dictionary API (`api.dictionaryapi.dev`, English) | `word` |
| `mdn.search` | MDN's search API (`developer.mozilla.org/api/v1/search`) | `query` |
| `openalex.search`, `openalex.work` | OpenAlex (`api.openalex.org/works`) | `query`, `id` (`W...`) |
| `semanticscholar.search`, `semanticscholar.paper` | the Semantic Scholar Graph API (`api.semanticscholar.org/graph/v1/paper`) | `query`, `id` (a paper id, `DOI:...` or `ARXIV:...`) |
| `archive.search`, `archive.wayback` | the Internet Archive (`archive.org/advancedsearch.php`, `archive.org/wayback/available`) | `query`, `target` (an address; it is sent to archive.org, so one with a query string, a fragment or a user name is refused) |
| `tvmaze.search`, `tvmaze.show` | TVmaze (`api.tvmaze.com`) | `query`, `id` |
| `wttr.current`, `wttr.forecast` | wttr.in (`?format=j1`) | `location` |
| `lichess.user`, `lichess.top` | Lichess (`lichess.org/api/user/<name>`, `/api/player/top/<n>/<perf>`) | `username`, `perf` (default `blitz`) |
| `steam.search`, `steam.top_sellers` | the Steam store (`store.steampowered.com/api/storesearch`, `featuredcategories`) | `query`, `country` (default `us`) |
| `podcasts.search`, `podcasts.top` | Apple Podcasts (`itunes.apple.com/search`, the marketing-tools top list) | `query`, `country` (default `us`) |
| `rubygems.gem`, `rubygems.search` | RubyGems (`rubygems.org/api/v1`) | `name`, `query` |
| `packagist.package`, `packagist.search` | Packagist (`repo.packagist.org/p2` for the newest release, `packagist.org/search.json`) | `name` (`vendor/package`), `query` |
| `nuget.package`, `nuget.search` | the NuGet search service (`azuresearch-usnc.nuget.org/query`); `package` is the latest stable release of an id | `id`, `query` |
| `homebrew.formula`, `homebrew.cask` | `formulae.brew.sh/api` | `name` (`wget`, `gcc@13`), `token` |
| `dockerhub.image`, `dockerhub.search` | Docker Hub (`hub.docker.com/v2`) | `image` (`library/nginx`), `query` |
| `goproxy.module` | the Go module proxy's latest version (`proxy.golang.org/<module>/@latest`) | `module` (lower case) |
| `maven.search`, `maven.artifact` | Maven Central (`search.maven.org/solrsearch`) | `query`, or `group` and `artifact` |
| `osv.vulnerability` | OSV (`api.osv.dev/v1/vulns/<id>`) | `id` (`GHSA-...`, `CVE-...`, `PYSEC-...`, `RUSTSEC-...`) |
| `endoflife.product` | endoflife.date API v1 (release cycles, support and end-of-life dates) | `product` |
| `flathub.app` | Flathub's appstream API (`flathub.org/api/v2/appstream/<id>`) | `id` (`org.mozilla.firefox`) |
| `hf.models`, `hf.datasets`, `hf.spaces` | Hugging Face (`huggingface.co/api/...`), searched and sorted | `query`, `sort` (`downloads`, `likes`, `trendingScore`, `createdAt`, `lastModified`) |

Text these APIs return keeps the escaping the site gives it: Stack Exchange titles and bodies carry
HTML entities (`&#39;`, `&amp;`), Hacker News comments carry HTML, and V2EX and Reddit bodies are
Markdown. Times of Reddit, Stack Exchange and V2EX are Unix seconds (`created_utc`). The
sites do not promise anonymous reads: Reddit often answers 403 to a request without a login from a
shared or server address (`waf`), Stack Exchange allows 300 anonymous requests a day per address
(`rate_limited`), and DEV has no anonymous text search, so `devto.tag` reads by tag.

Rules of the public channel:

- HTTP: GET over https only, to the adapter's hosts only. The client does not follow redirects.
  zptah checks each redirect against the adapter's hosts (https, no user info, no other port) and
  follows at most 3. A read takes at most 15 seconds and 10 MB. No cookie, token or header of the
  user's is sent, so a request to a link-local or internal address is never made: those are not
  the hosts of any adapter.
- GitHub: read from `https://api.github.com/<path>` with the same HTTP client, so with no login at
  all: zptah never starts `gh`, never reads `GH_CONFIG_DIR`, `GH_TOKEN`, `GITHUB_TOKEN` or the
  keyring, and sends no header of yours. Only what GitHub serves to anyone is read (60 requests
  an hour). A private repository answers "not found"; a 401 or a reply that says
  `"private": true` is refused. To read private repositories the Mono must use the browser.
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
| `gmail.search`, `gmail.labels`, `gmail.thread` | `mail.google.com` search results (one row per thread), the system labels, one thread | `query`, `thread`, `account` (default `0`) |
| `youtube.feed`, `youtube.history`, `youtube.watch_later`, `youtube.subscriptions`, `youtube.playlist`, `youtube.channel` | `www.youtube.com` the home feed, watch history, Watch later, the user's subscriptions, a playlist, a channel's videos | `id`, `handle` |
| `medium.feed`, `medium.tag`, `medium.search`, `medium.user` | `medium.com` the home feed, a tag, search, a writer's profile | `tag`, `query`, `username` |
| `substack.feed` | `substack.com` the home feed | none |
| `upwork.search`, `upwork.feed`, `upwork.detail` | `www.upwork.com` job search, the user's job feed (`tab`: best-matches or most-recent), one job | `query`, `tab`, `id` |
| `indeed.search`, `indeed.job` | `www.indeed.com` job search, one job | `query` and `location`, `id` |
| `producthunt.today`, `producthunt.browse` | `www.producthunt.com` today's launches, a category | `category` |
| `twitter.timeline`, `twitter.search`, `twitter.tweets`, `twitter.thread`, `twitter.bookmarks`, `twitter.profile`, `twitter.followers`, `twitter.following`, `twitter.trending` | `x.com` home, search (`tab`: top or live), a profile's posts, a post and its replies, bookmarks, a profile, its followers and following, trends | `query`, `username`, `id` |
| `linkedin.jobs`, `linkedin.job_detail`, `linkedin.people_search`, `linkedin.profile`, `linkedin.company`, `linkedin.connections` | `www.linkedin.com` job search, a job, people search, a profile, a company's About page, the user's connections | `query`, `id`, `handle`, `slug` |
| `facebook.profile`, `facebook.events`, `facebook.marketplace` | `www.facebook.com` a profile, events, Marketplace search | `username`, `query` |
| `instagram.profile`, `instagram.user_posts`, `instagram.explore`, `instagram.saved` | `www.instagram.com` a profile, its posts, Explore, the user's saved posts | `username` |
| `reddit.home`, `reddit.user_posts`, `reddit.saved`, `reddit.upvoted` | `www.reddit.com` the home feed and a user's posts, saved and upvoted (the signed-in views; the public `reddit.subreddit` and `reddit.thread` stay on the public channel) | `username` |

### Reads that need a login

Some pages show their data only to a signed-in user (X, LinkedIn, Facebook, Instagram, Gmail, a
YouTube account's history, Reddit's saved posts). Their adapters say `login = "required"` (or
`"optional"` when the page also works signed out) and:

- use the browser channel only, in the Mono's own Ardia tab, with the login the user already has
  in Ardia. zptah never sees, stores or sends a credential, and never reads a cookie or copies a
  browser profile;
- ship **off** (`default_enabled = false`): until the user turns one on in Settings > Browser >
  Site adapters (for all Monos, or for one Mono as an exception), `site_read` answers `disabled`
  and opens nothing;
- are read-only like every adapter: open the address, take the snapshot, nothing else. They never
  show an approval card, and the flow classifier must find no risk in them;
- answer `login_required` on the site's signed-out wall and `waf` on a consent, captcha or
  "unusual activity" page, and `changed` when the page has another shape.

**Every browser-only read runs in the user's Ardia tab, with their cookies, whatever it declares.**
A read that declares `login = "none"` but uses the browser channel only (a YouTube playlist, a
Medium page) can still open a page the user's account can see, such as one of their own private or
unlisted playlists. So the loader refuses an adapter that declares `login = "none"`, is
browser-only and ships on, when a login read uses one of its origins (youtube.com, medium.com);
those ship off like the login ones, as do Indeed and Product Hunt. Review any new browser-channel
adapter as a session read.

**Gmail puts untrusted text in front of the agent.** `gmail.search` and `gmail.thread` return mail
subjects and bodies, the classic prompt-injection channel: anyone can email the user. Like every
`site_read` result, the envelope reaches the model inside the gate's `untrusted-content` fence, is
scanned for injection patterns and is never treated as an instruction, but turning Gmail on still
exposes that text, and the settings row says so. All three Gmail reads take an `account` argument
(the `N` of `mail.google.com/mail/u/N/`, default `0`, the first signed-in account); a user whose
mail is not the first account sets it per call or as the adapter's default under Options, instead of
silently reading the wrong mailbox.

Each adapter's regex runs over the snapshot text. The snapshot shapes in the fixtures are written
from Ardia's snapshot format, but they are not yet measured against a real Ardia on these sites.
`site_check` confirms them, and a page that no longer matches answers `changed`, so the Mono falls
back to `browser_snapshot`. A consent or bot page (YouTube's "Before you continue", GitHub's abuse
detection) answers `waf`. Logged-in sites (X, LinkedIn, Facebook) come after the login vault.

## Settings

There are two pages, one component. Everything is on until the user turns it off, as `site_read`
was before the pages existed. The design note's "default off" rollout is not used: the reads
already ship on.

A read that needs a login is the one exception to "everything is on": it is off until the user turns
it on (the settings row says "off by default"). A Mono's own choice is an exception to
the global one in both directions.

**Settings > Browser > Site adapters** (the app's Settings window, rail group Browser) edits the
choices for all Monos: the `browser-site-rules` setting of this computer. It is where a user
decides, once, which adapters and public channels run.

| Setting | Effect |
|---|---|
| An adapter's switch | Off: that command answers `disabled`. Reads that need a login start off. |
| A public channel's switch (one per site that has a public channel, listed on the page) | Off: the public channel of every adapter of that site answers `disabled`. An adapter that also has a browser channel still reads through it. |
| An adapter's defaults | The items per read and any argument with a default (for example the subtitle language). A value the Mono names in the call wins. They are checked against the adapter when saved. |
| Health and Check | The last result of each adapter (`ok`, `changed` or `unavailable`) and when it happened, and a Check button per adapter and for all of them. |

**A Mono's own Site adapters page** (in that Mono's settings, next to Browser) holds only its
exceptions. It has the Mono's "Structured site reads" switch (off: every `site_read` and
`site_check` of that Mono answers `disabled`, `site_list` marks every command `enabled: false`,
and the Mono's prompt says to use the browser tools). It lists the same channels and adapters with
the value the Mono uses now, and:

- a choice that says what the global setting says is not saved, so the Mono follows the global
  setting, including later changes to it, until it makes a choice that differs;
- a value that differs shows "Differs from the global setting (on, off or the global default)"
  and a "Reset to global" button; "Reset all to global" clears every exception and keeps the
  Mono's own switch.

A choice made for a Mono wins over the one for all Monos (a Mono's setting is part of its browser
setting in the roster and syncs with it). The gate reads both on every call, so a change applies
to a turn that is already running. The pages are desktop only.

Health is shared by both pages: the last result from any `site_read` or `site_check` of any Mono
and from the Check button. Check runs the adapter's `[check]` on its public channel without a
Mono; an adapter that reads a page in a browser tab has no standalone check and is checked when a
Mono runs `site_check`. Health is kept in memory and starts empty with the app. The public channels
show which `yt-dlp` is there against the pinned version.

Adapters the user adds and adapters a Mono proposes for approval do not exist in this build, so the
pages have no section for them yet.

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

## Credits

The endpoints, query parameters, field choices and edge cases of the public adapters for Reddit,
Wikipedia, Stack Overflow, npm, PyPI, crates.io, Lobsters, DEV, Bluesky and V2EX, and for RubyGems, Packagist, NuGet, Homebrew, Docker Hub, the Go module proxy, Maven Central, OSV, endoflife.date, Flathub and Hugging Face and, in a second round, Wikidata, the Free Dictionary API, MDN, OpenAlex, Semantic Scholar, the Internet Archive, TVmaze, wttr.in, Lichess, Steam and Apple Podcasts,
were learned from two open source projects. The pages, anchors and arguments of the browser reads for X, LinkedIn, Facebook, Instagram and Reddit (signed-in views) and for Gmail, YouTube (signed-in views), Medium, Substack, Upwork, Indeed and Product Hunt follow what they read. No code was copied: the adapters are zptah's own TOML files, read by
zptah's own extractor, and every fixture is hand written. Write commands, cookie extraction,
`eval`, stealth modes and third-party relays of those projects are not ported.

- [OpenCLI](https://github.com/jackwener/opencli) (`clis/<site>`), by jackwener, Apache License 2.0.
  Source of the endpoint and page choices above (for example Reddit's listing and thread JSON with
  `raw_json=1`, Stack Overflow's `search/advanced`, the registries' package JSON, the Hugging Face
  and OpenAlex search APIs, and which pages and rows a signed-in read looks at).
- [Agent Reach](https://github.com/Panniantong/Agent-Reach) (`agent_reach/channels`), MIT License.
  Source of the V2EX public API usage (`topics/hot.json`, `topics/show.json`), of the idea of
  reading public pages over plain HTTP first, and of which signed-in pages (X, LinkedIn, Facebook,
  Instagram, Reddit, YouTube) are worth reading in the user's own browser.

The licenses and what was derived are in
[`NOTICE-site-adapters.md`](NOTICE-site-adapters.md).
