# Notice: the bundled site adapters

The adapters under `crates/monocode-core/src/mono/browser/sites/adapters/` for
`reddit`, `wikipedia`, `stackoverflow`, `npm`, `pypi`, `crates`, `lobsters`, `devto`, `bluesky` and
`v2ex`, and for RubyGems, Packagist, NuGet, Homebrew, Docker Hub, the Go module proxy, Maven Central, OSV, endoflife.date, Flathub and Hugging Face; Wikidata, the Free Dictionary API, MDN, OpenAlex, Semantic Scholar, the Internet Archive, TVmaze, wttr.in, Lichess, Steam and Apple Podcasts, and the browser reads for X, LinkedIn, Facebook, Instagram and Reddit (signed-in views); Gmail, YouTube (signed-in views), Medium, Substack, Upwork, Indeed and Product Hunt,
were written with knowledge of the endpoints, pages, parameters and field choices used by the two
projects below. The files are original TOML (the adapter format of `docs/browser/site-read.md`);
no source code of these projects is included or linked. This notice names them as a courtesy and
to meet the attribution terms of their licenses.

## OpenCLI

- Project: https://github.com/jackwener/opencli (`clis/<site>`)
- License: Apache License, Version 2.0
- Copyright 2025 jackwener
- Derived from it: which public endpoints to call for Reddit, Wikipedia, Stack Overflow, npm,
  PyPI, crates.io, Lobsters, DEV and Bluesky and the sites listed above, the query parameters (for example `raw_json=1` for
  Reddit and `search/advanced` for Stack Overflow), which pages a signed-in read opens, and which
  fields of each reply are worth returning.

The license text: http://www.apache.org/licenses/LICENSE-2.0

## Agent Reach

- Project: https://github.com/Panniantong/Agent-Reach (`agent_reach/channels`)
- License: MIT License
- Copyright (c) 2025 Agent Eyes
- Derived from it: the use of V2EX's public JSON API (`/api/topics/hot.json`,
  `/api/topics/show.json`), the approach of reading public pages over plain HTTP before a
  browser, and which signed-in pages are worth reading in the user's own browser.

Permission notice of the MIT License: Permission is hereby granted, free of charge, to any person
obtaining a copy of this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to use, copy, modify,
merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons
to whom the Software is furnished to do so, subject to the following conditions: The above
copyright notice and this permission notice shall be included in all copies or substantial
portions of the Software. THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE
LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
