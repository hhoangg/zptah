// The zptah OS landing page (v3): a realistic, bright desktop OS (menu bar, desktop icons, windows with toolbars,
// sidebars and tabs, a dock, context menus, notifications) with felt plush Monos living on it. Every window has its own
// path (WINDOWS[].path); the build writes one copy of the page per path with that window open and its own title and
// description, so deep links work without script. js/os.js turns the links into a window manager. `renderPage` is pure.
import { glyphSprite, iosApp, nativeApp, nativeTitlebar } from './native.mjs';
import { AGENTS, BREW, CHANGELOG, CREW, DOCS, LATEST, PRODUCTS, RELEASES, REPO, doc } from './content.mjs';

export const SITE = 'https://zptah.app';
export const BETA_SITE = 'https://beta.zptah.app';
const IMG = '/landing/v3';
const TITLE = 'zptah - your AI workshop';
const DESCRIPTION =
  'zptah is an open source native desktop app that runs Claude Code, Codex, Cursor and more side by side, each task in its own worktree, with Monos that keep watch and ping your phone.';
const OG_DESCRIPTION = 'Run the coding agents you already use side by side, each task in its own worktree, with Monos that keep watch.';

/** Where the web app lives for a target: relative on the official host, absolute everywhere else. */
export function appLinks(target) {
  const base = target === 'prod' ? '' : SITE;
  return { login: `${base}/login`, register: `${base}/register`, privacy: `${base}/privacy` };
}

/**
 * The windows. `path` opens it, `icon` is its felt icon, `w`/`h` its size on a desktop and `x`/`y` where it opens
 * (x in % of the desktop width, y in px). `desc` is the meta description of its page.
 */
export const WINDOWS = [
  { id: 'home', title: 'Workshop', path: '/', icon: 'icon-projects', w: 920, h: 640, x: 14, y: 18, desc: DESCRIPTION },
  { id: 'product', title: 'Product', path: '/product/', icon: 'icon-browser', w: 960, h: 660, x: 20, y: 40, desc: 'Monos, parallel agents, worktrees and sandboxes, phone approvals, browser automation, workflows and self-hosting in zptah.' },
  { id: 'pricing', title: 'Download & pricing', path: '/download/', icon: 'icon-download', w: 820, h: 640, x: 26, y: 54, desc: 'zptah is free and open source (MIT). Download it for macOS, Linux and Windows.' },
  { id: 'docs', title: 'Docs', path: '/docs/', icon: 'icon-docs', w: 980, h: 640, x: 18, y: 30, desc: 'Get started with zptah: install, providers, Monos, remote machines, cloud workspaces and the web companion.' },
  { id: 'changelog', title: 'Changelog', path: '/changelog/', icon: 'icon-changelog', w: 760, h: 620, x: 34, y: 46, desc: 'What is new in zptah, release by release.' },
  { id: 'about', title: 'About zptah', path: '/about/', icon: 'hero-idle', w: 820, h: 620, x: 30, y: 60, desc: 'The story of zptah, the workshop and the Hero Mono.' },
  { id: 'terminal', title: 'Terminal', path: '/terminal/', icon: 'icon-terminal', w: 680, h: 440, x: 42, y: 90, desc: 'Watch a zptah sandbox build a branch and open a pull request.' },
  { id: 'chat', title: 'zptah', path: '/chat/', icon: 'icon-sessions', w: 1120, h: 700, x: 12, y: 16, desc: 'Try the zptah desktop app: chat with a Mono, watch a session run and approve a command. Demo data only.' },
  { id: 'iphone', title: 'zptah for iPhone', path: '/iphone/', icon: 'icon-phone', w: 372, h: 780, x: 76, y: 12, desc: 'A preview of the native zptah iPhone app in development: your desktops, Monos, sessions and approvals.' },
  { id: 'adopt', title: 'Mono adoption center', path: '/adopt/', icon: 'crew-yellow', w: 860, h: 600, x: 38, y: 70, desc: 'Meet the zptah crew: Tess, Vio, Sunny, Blu and Moss.' },
  { id: 'trash', title: 'Trash', path: '/trash/', icon: 'icon-trash', w: 640, h: 420, x: 48, y: 110, desc: 'Where old apps go to rest.' },
];
export const ROUTES = WINDOWS.map((w) => w.path);
const byId = Object.fromEntries(WINDOWS.map((w) => [w.id, w]));

const DESKTOP_LEFT = ['home', 'product', 'docs', 'pricing', 'changelog'];
const DESKTOP_RIGHT = ['chat', 'iphone', 'terminal', 'adopt', 'about', 'trash'];
const PHONE_APPS = ['home', 'iphone', 'product', 'docs', 'pricing', 'changelog', 'terminal', 'adopt', 'about', 'trash'];
const DOCK = ['home', 'chat', 'iphone', 'product', 'terminal', 'docs', 'pricing'];
const LABEL = { home: 'Workshop', pricing: 'Download', chat: 'zptah app', iphone: 'iPhone app', about: 'About', adopt: 'Adopt a Mono' };
const label = (id) => LABEL[id] || byId[id].title;

// ---- Small pieces ----

/** 987 -> 987, 1234 -> 1.2k, 12345 -> 12k: the GitHub star count of the menu bar. */
export const fmtStars = (n) => (n < 1000 ? String(n) : n < 10000 ? `${(n / 1000).toFixed(1).replace(/\.0$/, '')}k` : `${Math.round(n / 1000)}k`);
const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const PATHS = {
  back: 'M15 18l-6-6 6-6',
  fwd: 'M9 18l6-6-6-6',
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zm9 16l-4.3-4.3',
  link: 'M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1',
  side: 'M4 5h16v14H4zM9 5v14',
  down: 'M12 4v11m-5-5l5 5 5-5M5 20h14',
  ext: 'M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5',
  copy: 'M9 9h10v10H9zM5 15V5h10',
  check: 'M5 12l4 4 10-10',
  chev: 'M6 9l6 6 6-6',
  star: 'M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1L3.2 9.5l6.1-.9z',
  wifi: 'M2 9a15 15 0 0 1 20 0M5.5 12.5a10 10 0 0 1 13 0M9 16a5 5 0 0 1 6 0M12 19.5h.01',
  gh: 'M9 19c-4 1.3-4-2-6-2.5m12 4.5v-3.5a3 3 0 0 0-.8-2.3c2.8-.3 5.8-1.4 5.8-6.2a4.8 4.8 0 0 0-1.3-3.3 4.5 4.5 0 0 0-.1-3.3s-1-.3-3.4 1.3a11.6 11.6 0 0 0-6 0C6.8 2.4 5.8 2.7 5.8 2.7a4.5 4.5 0 0 0-.1 3.3A4.8 4.8 0 0 0 4.4 9.3c0 4.8 3 5.9 5.8 6.2a3 3 0 0 0-.8 2.3V21',
  apple: 'M16.4 12.6c0-2.6 2.1-3.8 2.2-3.9a4.8 4.8 0 0 0-3.8-2c-1.6-.2-3.1.9-3.9.9s-2-.9-3.4-.9a5 5 0 0 0-4.2 2.6c-1.8 3.1-.5 7.7 1.3 10.2.9 1.2 1.9 2.6 3.2 2.6s1.8-.8 3.3-.8 2 .8 3.4.8 2.2-1.3 3-2.5a10 10 0 0 0 1.4-2.8 4.3 4.3 0 0 1-2.5-4.2zM13.9 5.1A4.4 4.4 0 0 0 15 1.9a4.5 4.5 0 0 0-2.9 1.5 4.2 4.2 0 0 0-1.1 3.1 3.7 3.7 0 0 0 2.9-1.4z',
  linux: 'M12 3c-2 0-3 1.8-3 4 0 1.5-2.5 4-3 6.5S5 19 8 20h8c3-1 2.5-4 2-6.5S15 8.5 15 7c0-2.2-1-4-3-4z',
  win: 'M3 5.5l7.5-1v7H3zm8.5-1.2L21 3v8.5h-9.5zM3 12.5h7.5v7L3 18.5zm8.5 0H21V21l-9.5-1.3z',
};
const svg = (name, cls = 'ic') => `<svg class="${cls}" viewBox="0 0 24 24" aria-hidden="true"><path d="${PATHS[name]}"/></svg>`;
const img = (name, alt, w, h, { lazy = true, cls = '' } = {}) =>
  `<img src="${IMG}/${name}.webp" alt="${esc(alt)}" width="${w}" height="${h}"${lazy ? ' loading="lazy" decoding="async"' : ''}${cls ? ` class="${cls}"` : ''}>`;
const ext = (href, text, cls = '') => `<a href="${href}" target="_blank" rel="noopener"${cls ? ` class="${cls}"` : ''}>${text}${svg('ext', 'ic xs')}</a>`;
const open = (id, text, cls = '', extra = '') => `<a href="${byId[id].path}${extra}" data-open="${id}"${cls ? ` class="${cls}"` : ''}>${text}</a>`;
const copyRow = `<div class="copy"><code>${BREW}</code><button class="btn sm ghost" data-copy="${BREW}" aria-label="Copy the Homebrew command">${svg('copy', 'ic sm')}<span>Copy</span></button></div>`;
const crewImg = (c, w = 120) => img(`crew-${c.color}`, `${c.name}, the ${c.color} Mono holding ${c.prop}`, w, Math.round(w * 1.08));

// ---- Window bodies ----

function home() {
  const tour = [
    ['sessions', 'Sessions', 'feat-parallel-agents', 'Every agent as a tab', 'Claude Code in one tab, Codex in the next, Cursor split beside them. The composer is the input; tabs are sessions.'],
    ['worktrees', 'Worktrees', 'feat-worktree-sandbox', 'One desk per task', 'Each task gets its own git worktree, sandbox or cloud box, so parallel agents never trip over each other.'],
    ['monos', 'Monos', 'hero-working-laptop', 'Helpers that keep watch', 'Ask a Mono in plain words. It starts the session, watches CI and asks you before anything risky.'],
    ['phone', 'Phone', 'feat-phone-approvals', 'Say yes from the couch', 'Approvals and Mono chats follow you to zptah.app, end-to-end encrypted after pairing.'],
  ];
  return `<div class="page">
<section class="hero">
  <div class="hero-copy">
    <p class="eyebrow"><span class="pill new">New</span> ${open('changelog', `zptah ${LATEST}: one-click Mono actions &rarr;`)}</p>
    <h1 id="hero-h">Your AI coding agents,<br><span class="hl">one cozy workshop.</span></h1>
    <p class="lede">zptah is a native desktop app that runs Claude Code, Codex, Cursor and ${AGENTS.length - 3} more side by side. Every task gets its own worktree, and a Mono keeps watch so you can step away.</p>
    <div class="ctas">
      <a class="btn pri lg" href="${RELEASES}/latest" data-celebrate="Download">${svg('apple', 'ic fill')}Download for Mac</a>
      ${open('chat', 'Talk to a Mono', 'btn lg')}
    </div>
    <p class="fine">Free and open source. Apple silicon. Also for ${open('pricing', 'Linux and Windows')}.</p>${copyRow}
  </div>
  <figure class="hero-art">${img('hero-wave', 'The Hero Mono, a pink felt plush with a tool satchel, waving hello', 360, 389, { lazy: false })}</figure>
</section>
<section class="proof" aria-label="At a glance">
  <div><b>${AGENTS.length}</b><span>coding agents</span></div>
  <div><b>3</b><span>platforms</span></div>
  <div><b>MIT</b><span>open source</span></div>
  <div><b>0</b><span>tokens resold</span></div>
</section>
<section class="agents" aria-label="Works with"><p>Works with the agents you already pay for</p><ul>${AGENTS.map((a) => `<li>${a}</li>`).join('')}</ul></section>
<section class="tour" data-tabs>
  <h2>A quick tour</h2>
  <div class="seg" role="tablist" aria-label="Quick tour">${tour.map(([id, t], i) => `<button role="tab" id="tt-${id}" aria-controls="tp-${id}" aria-selected="${i === 0}" tabindex="${i === 0 ? 0 : -1}">${t}</button>`).join('')}</div>
  ${tour.map(([id, , art, h, p], i) => `<div class="tour-panel" role="tabpanel" id="tp-${id}" aria-labelledby="tt-${id}"${i ? ' hidden' : ''}><div><h3>${h}</h3><p>${p}</p>${open('product', 'Read more &rarr;', 'more', `#${id === 'sessions' ? 'agents' : id}`)}</div>${img(art, '', art.startsWith('hero') ? 300 : 420, art.startsWith('hero') ? 324 : 280)}</div>`).join('')}
</section>
<section class="flow"><h2>How a task flows</h2><ol>
  <li><b>Ask</b><span>Type it in the composer, or tell a Mono: &ldquo;Add retries to the webhooks, tests green.&rdquo;</span></li>
  <li><b>Branch</b><span>zptah makes a worktree, so this task never touches your other work.</span></li>
  <li><b>Watch</b><span>The agent streams its work. A Mono keeps an eye on it and on CI.</span></li>
  <li><b>Approve</b><span>Risky commands wait for a yes, on the desktop or your phone.</span></li>
  <li><b>Review</b><span>Read the diff, turn by turn, then open the pull request.</span></li>
</ol></section>
<section class="cards3">
  ${open('product', `<b>Product</b><span>Seven things zptah does, with pictures.</span>`, 'card')}
  ${open('docs', `<b>Docs</b><span>Install, pair your phone, meet your Monos.</span>`, 'card')}
  ${open('terminal', `<b>Watch a build</b><span>A sandbox builds a branch and opens a PR.</span>`, 'card')}
</section>
<footer class="foot"><span>&copy; 2026 zptah &middot; MIT</span><span>${ext(REPO, 'GitHub')} &middot; ${open('about', 'About')} &middot; <a href="__PRIVACY__">Privacy</a></span></footer>
</div>`;
}

function product() {
  const nav = [['overview', 'Overview'], ...PRODUCTS.map((p) => [p.id, p.label])];
  const overview = `<article class="prod" id="p-overview" data-pane="overview"><p class="crumb">Product</p><h2>Everything zptah does</h2><p class="lede">One native window for every coding agent you use, and a crew of Monos that work while you do something else.</p>
<div class="grid2">${PRODUCTS.map((p) => `<a class="tile" href="#${p.id}" data-pane-link="${p.id}">${img(p.art, '', 240, p.art.startsWith('hero') ? 240 : 160)}<b>${p.label}</b><span>${p.card}</span></a>`).join('')}</div></article>`;
  const pages = PRODUCTS.map(
    (p) => `<article class="prod" id="p-${p.id}" data-pane="${p.id}" hidden><p class="crumb">Product &rsaquo; ${p.label}</p><h2>${p.title}</h2>
<div class="prod-hero"><p class="lede">${p.lede}</p>${img(p.art, '', p.art.startsWith('hero') ? 260 : 420, p.art.startsWith('hero') ? 260 : 280)}</div>
<ul class="points">${p.points.map(([t, d]) => `<li><b>${t}</b><span>${d}</span></li>`).join('')}</ul>
${p.table ? `<table class="spec"><tbody>${p.table.map(([k, v]) => `<tr><th scope="row">${k}</th><td>${v}</td></tr>`).join('')}</tbody></table>` : ''}
<div class="next">${open('pricing', 'Download zptah', 'btn pri')}${open('docs', 'Read the docs', 'btn')}</div></article>`,
  ).join('');
  return `<div class="split"><nav class="sidebar" aria-label="Product pages"><p class="side-h">Product</p>${nav.map(([id, t], i) => `<a href="#${id}" data-pane-link="${id}"${i === 0 ? ' aria-current="page"' : ''}>${t}</a>`).join('')}
<p class="side-h">Compare</p><a href="#compare" data-pane-link="compare">zptah vs. a terminal</a></nav>
<div class="main" data-panes>${overview}${pages}${compare()}</div></div>`;
}

function compare() {
  const rows = [
    ['Many agents at once', 'Tabs and splits', 'Many terminal windows'],
    ['Isolated tasks', 'A worktree per task', 'You make the branches'],
    ['Know when it needs you', 'A Mono pings your phone', 'Check back now and then'],
    ['Approve a risky command', 'A card, from anywhere', 'Walk back to the laptop'],
    ['Review the change', 'Diff view, per-turn recordings', 'git diff'],
    ['Cost', 'Free (MIT)', 'Free'],
  ];
  return `<article class="prod" id="p-compare" data-pane="compare" hidden><p class="crumb">Product &rsaquo; Compare</p><h2>zptah vs. a pile of terminal tabs</h2><p class="lede">A terminal is great. zptah keeps the CLI agents you run in it, and adds the parts that are hard to juggle by hand.</p>
<table class="cmp"><thead><tr><th scope="col"></th><th scope="col">zptah</th><th scope="col">Terminal tabs</th></tr></thead><tbody>${rows.map(([a, b, c]) => `<tr><th scope="row">${a}</th><td><span class="yes">${svg('check', 'ic sm')}</span>${b}</td><td>${c}</td></tr>`).join('')}</tbody></table>
<p class="note">Fair warning: you will still open a terminal. zptah has one built in.</p></article>`;
}

function pricing() {
  const plats = [
    ['apple', 'macOS', 'Apple silicon (arm64)', '.zip, Homebrew cask', RELEASES + '/latest'],
    ['linux', 'Linux', 'x86_64', 'AppImage, .deb, .rpm', RELEASES + '/latest'],
    ['win', 'Windows', 'x86_64', 'Installer (.exe)', RELEASES + '/latest'],
  ];
  const faq = [
    ['Is it really free?', 'Yes. zptah is MIT licensed and does not sell tokens. You bring the agent subscriptions you already have.'],
    ['Do I need an account?', 'Not for the desktop app. The web companion at zptah.app uses a passkey account so your phone can reach your desktop.'],
    ['Which agents work?', `${AGENTS.join(', ')}.`],
    ['Is my Mac signed?', 'The macOS build is ad-hoc signed, not notarized; Homebrew handles the quarantine for you. Updates are signed.'],
    ['Coming from Monoptah?', 'Settings > Advanced > Import from Monoptah copies conversations, settings, sign-ins and Monos.'],
  ];
  return `<div class="page">
<h2 class="center">Free. Really.</h2><p class="lede center">zptah is open source. Your only bill is the agents you already use.</p>
<div class="plans">
  <div class="plan hi"><p class="plan-n">Desktop app</p><p class="price">$0</p><ul><li>Every supported agent</li><li>Worktrees, sandboxes, cloud</li><li>Monos, habits, workflows</li><li>Signed auto-updates</li></ul><a class="btn pri" href="${RELEASES}/latest" data-celebrate="Download">${svg('down', 'ic')}Download</a></div>
  <div class="plan"><p class="plan-n">Web companion</p><p class="price">$0</p><ul><li>zptah.app on any phone</li><li>Approvals and Mono chats</li><li>End-to-end encrypted</li><li>Passkey sign-in</li></ul><a class="btn" href="__LOGIN__">Open the web app</a></div>
  <div class="plan"><p class="plan-n">Self-host</p><p class="price">$0<small> + your server</small></p><ul><li>Deploy the web companion yourself</li><li>zptah-host on any SSH box</li><li>Your origin, your passkeys</li><li>MIT, read every line</li></ul>${ext(REPO, 'Source code', 'btn')}</div>
</div>
<h3>Platforms</h3>
<table class="tbl"><thead><tr><th scope="col">Platform</th><th scope="col">Arch</th><th scope="col">Package</th><th scope="col"><span class="sr-only">Download</span></th></tr></thead><tbody>
${plats.map(([i, n, a, p, h]) => `<tr><th scope="row">${svg(i, 'ic fill')}${n}</th><td>${a}</td><td>${p}</td><td><a class="btn sm" href="${h}" data-celebrate="Download">Download</a></td></tr>`).join('')}
</tbody></table>
${copyRow}
<p class="fine">Latest: <b>${LATEST}</b> &middot; ${ext(RELEASES, 'All releases')} &middot; ${ext(doc('docs/install.md'), 'Linux install notes')}</p>
<h3>Questions</h3><div class="faq">${faq.map(([q, a]) => `<details><summary>${q}</summary><p>${a}</p></details>`).join('')}</div>
</div>`;
}

function docs() {
  const groups = [...new Set(DOCS.map((d) => d.group))];
  const slug = (t) => t.toLowerCase().replace(/[^a-z0-9]+/g, '-');
  return `<div class="split three"><nav class="sidebar" aria-label="Docs"><label class="side-search">${svg('search', 'ic sm')}<input type="search" placeholder="Filter docs" aria-label="Filter docs" data-docs-filter></label>
${groups.map((g) => `<p class="side-h">${g}</p>${DOCS.filter((d) => d.group === g).map((d, i) => `<a href="#${d.id}" data-pane-link="${d.id}"${d.id === 'quick-start' ? ' aria-current="page"' : ''}>${d.title}</a>`).join('')}`).join('')}</nav>
<div class="main" data-panes>${DOCS.map(
    (d, i) => `<article class="docpage" id="d-${d.id}" data-pane="${d.id}"${i ? ' hidden' : ''}><p class="crumb">Docs &rsaquo; ${d.group}</p><h2>${d.title}</h2>
${d.sections.map(([h, p]) => `<h3 id="${d.id}-${slug(h)}">${h}</h3><p>${p}</p>`).join('')}
<p class="callout">This is a summary. The full page is ${ext(doc(d.src), d.src)} in the repository.</p>
<aside class="toc" aria-label="On this page"><p>On this page</p>${d.sections.map(([h]) => `<a href="#${d.id}-${slug(h)}">${h}</a>`).join('')}</aside></article>`,
  ).join('')}</div></div>`;
}

function changelog() {
  return `<div class="page narrow"><div class="row between"><h2>Changelog</h2><div class="seg sm" role="group" aria-label="Show"><button aria-pressed="true" data-log="all">All</button><button aria-pressed="false" data-log="feat">Features</button><button aria-pressed="false" data-log="fix">Fixes</button></div></div>
<p class="lede">Release notes of the native app. ${ext(RELEASES, 'Everything on GitHub')}</p>
<ol class="log">${CHANGELOG.map(
    (r, i) => `<li><div class="log-meta"><time datetime="${r.date}">${new Date(r.date + 'T12:00:00Z').toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric', timeZone: 'UTC' })}</time>${i === 0 ? '<span class="pill new">Latest</span>' : ''}</div><div><h3>zptah ${r.v}</h3><ul>${r.feat.map((f) => `<li data-kind="feat"><span class="tag feat">New</span>${f}</li>`).join('')}${r.fix.map((f) => `<li data-kind="fix"><span class="tag fix">Fix</span>${f}</li>`).join('')}</ul></div></li>`,
  ).join('')}</ol></div>`;
}

function about() {
  return `<div class="page narrow">
<div class="about-hero">${img('hero-idle', 'The Hero Mono, standing with its satchel of tools', 200, 216)}<div><p class="eyebrow">About</p><h2>A workshop, not a chat window</h2><p class="lede">zptah started from a simple itch: running three coding agents at once felt like juggling terminal tabs in the dark.</p></div></div>
<h3>The story</h3>
<p>zptah began as Monoptah, a fork of ${ext('https://github.com/hardbeat920/monocode', 'MonoCode')} by hardbeat920, and grew into its own app. The first version was a Tauri app; it was rewritten as a native Rust and GPUI app that starts fast and stays light. Thanks to the upstream author and contributors.</p>
<h3>The workshop</h3>
<p>Think of a workshop with many benches. Each task gets a bench of its own (a worktree), each agent works at one, and nobody borrows tools without asking. You walk around, look over shoulders (the diff view) and say yes or no.</p>
<h3>The Hero Mono</h3>
<p>The pink plush with the satchel is the Hero Mono. It carries a pencil, a circuit board, a wrench and a screwdriver, because a Mono does a bit of everything. On this desktop it waves when you point at it, works while a build runs, cheers when CI turns green, and falls asleep if you leave it alone.</p>
<h3>The crew</h3>
<div class="crew-row">${CREW.map((c) => `<button class="crew-card" data-chat-mono="${c.id}" aria-label="Chat with ${c.name}">${crewImg(c, 96)}<b>${c.name}</b><span>${c.job}</span></button>`).join('')}</div>
<p class="fine">This site is a playful tour; the real app is a fast native window. Made with felt, plain HTML and no framework.</p>
</div>`;
}

function terminal() {
  return `<div class="term" data-term><pre class="term-out" aria-live="off" data-term-out>alex@macbook ~/code/acme-web % zptah sandbox up --branch fix/empty-body</pre><p class="sr-only" aria-live="polite" data-term-status></p></div>`;
}

function chat() {
  return nativeApp();
}

function iphone() {
  return `<div class="phone-frame"><div class="phone-screen">${iosApp()}</div></div><p class="phone-cap">Preview of the native iPhone app in development. Demo data.</p>`;
}

function adopt() {
  return `<div class="page"><h2>Mono adoption center</h2><p class="lede">Five Monos looking for a repository to call home. Adoption is free, instant and entirely fictional.</p>
<div class="adopt">${CREW.map(
    (c) => `<article class="pet" data-color="${c.color}">${crewImg(c, 140)}<div><h3>${c.name}</h3><p class="pet-job">${c.job}</p><dl><dt>Likes</dt><dd>${c.likes}</dd><dt>Habit</dt><dd>${c.habit}</dd><dt>Quirk</dt><dd>${c.quirk}</dd></dl><div class="row"><button class="btn sm pri" data-adopt="${c.name}">Adopt ${c.name}</button><button class="btn sm" data-chat-mono="${c.id}">Say hi</button></div></div></article>`,
  ).join('')}</div>
<p class="fine">Real Monos are made in the app: pick a name, a provider and a personality. They do not need feeding.</p></div>`;
}

function trash() {
  const items = [
    ['Monoptah (Tauri).app', '612 MB', 'Application', 'Nov 2026'],
    ['node_modules', '1.9 GB', 'Folder', 'Every day'],
    ['works-on-my-machine.txt', '2 KB', 'Plain text', 'Before sandboxes'],
    ['final-final-v3-REAL.patch', '48 KB', 'Patch', 'Last Friday'],
  ];
  return `<div class="finder"><table class="tbl list" data-trash><thead><tr><th scope="col">Name</th><th scope="col">Size</th><th scope="col">Kind</th><th scope="col">Date deleted</th></tr></thead><tbody>${items.map(([n, s, k, d]) => `<tr tabindex="0"><th scope="row">${n}</th><td>${s}</td><td>${k}</td><td>${d}</td></tr>`).join('')}</tbody></table>
<p class="trash-msg" aria-live="polite" data-trash-msg></p>
<div class="finder-bar"><span data-trash-count>${items.length} items</span><span><button class="btn sm" data-trash-restore>Put Back</button> <button class="btn sm danger" data-trash-empty>Empty Trash</button></span></div></div>`;
}

const BODY = { home, product, pricing, docs, changelog, about, terminal, chat, iphone, adopt, trash };
const URLBAR = { home: '', product: 'product', pricing: 'download', docs: 'docs', changelog: 'changelog', about: 'about', terminal: 'terminal', chat: 'app', iphone: 'iphone', adopt: 'adopt', trash: 'trash' };

function win(w, isOpen, ctx) {
  const t = esc(w.title);
  const dark = w.id === 'terminal' ? ' dark' : '';
  const lights = `<div class="lights"><button class="lt close" data-act="close" aria-label="Close ${t}"></button><button class="lt min" data-act="min" aria-label="Minimize ${t}"></button><button class="lt zoom" data-act="zoom" aria-label="Zoom ${t}"></button></div>`;
  const toolbar =
    w.id === 'terminal' || w.id === 'trash' || w.id === 'iphone'
      ? `<div class="tb-title"><img src="${IMG}/${w.icon}.webp" alt="" width="16" height="16"><h2 id="wt-${w.id}">${w.id === 'terminal' ? 'Terminal &middot; sbx-7f3a &middot; 80&times;24' : t}</h2></div><div class="tb-right">${w.id === 'terminal' ? '<button class="btn sm ghost" data-replay>Run again</button>' : ''}</div>`
      : `<div class="nav-btns"><button class="tbtn" data-nav="back" aria-label="Back">${svg('back')}</button><button class="tbtn" data-nav="fwd" aria-label="Forward">${svg('fwd')}</button></div><h2 id="wt-${w.id}" class="sr-only">${t}</h2><div class="urlbar"><img src="${IMG}/${w.icon}.webp" alt="" width="16" height="16"><span>zptah.app/<b>${URLBAR[w.id]}</b></span></div><div class="tb-right"><button class="tbtn" data-share aria-label="Copy link to ${t}">${svg('link')}</button><button class="tbtn" data-search-open aria-label="Search">${svg('search')}</button></div>`;
  const kind = w.id === 'chat' ? ' app' : w.id === 'iphone' ? ' phone' : '';
  return `<section class="win${dark}${kind}" id="win-${w.id}" data-win="${w.id}" data-path="${w.path}" role="dialog" aria-labelledby="wt-${w.id}" tabindex="-1" style="--ww:${w.w}px;--wh:${w.h}px;--wx:${w.x}%;--wy:${w.y}px"${isOpen ? '' : ' hidden'}>
${w.id === 'chat' ? nativeTitlebar(lights) : `<header class="tb" data-drag>${lights}${toolbar}<a class="home-btn" href="/" data-act="close">${svg('back', 'ic sm')}Home</a></header>`}
<div class="wb">${BODY[w.id](ctx.demo)}</div><span class="grip" data-resize aria-hidden="true"></span></section>`;
}

const iconLink = (id, cls) => `<a class="${cls}" href="${byId[id].path}" data-open="${id}"><span class="ico"><img src="${IMG}/${byId[id].icon}.webp" alt="" width="64" height="64"></span><span class="lbl">${label(id)}</span></a>`;

function menus(link) {
  const dd = (id, name, items) => `<div class="mm"><button class="mm-btn" aria-haspopup="menu" aria-expanded="false" aria-controls="mm-${id}" data-menu="${id}">${name}</button><div class="dropdown" id="mm-${id}" role="menu" hidden>${items.join('')}</div></div>`;
  const it = (html) => html.replace(/^<a /, '<a role="menuitem" ').replace(/^<button /, '<button role="menuitem" ');
  const sep = '<hr role="separator">';
  return [
    dd('sys', `<img src="${IMG}/hero-idle.webp" alt="zptah menu" width="17" height="18">`, [it(open('about', 'About zptah')), sep, it('<button data-wake>Wake the Monos</button>'), it('<button data-wall>Change wallpaper</button>'), sep, it(`<a href="${link.login}">Open the web app</a>`), it(`<a href="${REPO}" target="_blank" rel="noopener">GitHub</a>`), sep, it('<button data-closeall>Close all windows</button>')]),
    `<span class="mm-app">zptah</span>`,
    dd('product', 'Product', [...PRODUCTS.map((p) => it(open('product', p.label, '', `#${p.id}`))), sep, it(open('product', 'Compare', '', '#compare'))]),
    dd('docs', 'Docs', [...DOCS.map((d) => it(open('docs', d.title, '', `#${d.id}`)))]),
    `<a class="mm-link" href="/download/" data-open="pricing">Pricing</a>`,
    `<a class="mm-link" href="/changelog/" data-open="changelog">Changelog</a>`,
    dd('more', 'More', [it(open('chat', 'Talk to a Mono')), it(open('adopt', 'Mono adoption center')), it(open('terminal', 'Terminal')), it(open('trash', 'Trash'))]),
  ].join('');
}

function head(target, site, w) {
  const robots = target !== 'prod';
  const origin = target === 'beta' ? BETA_SITE : site;
  const title = w.id === 'home' ? TITLE : `${w.title} - zptah`;
  const lines = [
    '<meta charset="utf-8">',
    '<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">',
    '<meta name="zptah-page" content="landing">',
    `<meta name="zptah-window" content="${w.path.replaceAll('/', '') || 'home'}">`,
    `<title>${esc(title)}</title>`,
    `<meta name="description" content="${esc(w.desc)}">`,
    '<meta name="theme-color" content="#F4EFE6">',
    '<meta name="color-scheme" content="light">',
  ];
  if (robots) lines.push('<meta name="robots" content="noindex, nofollow">');
  else lines.push(`<link rel="canonical" href="${site}${w.path}">`);
  lines.push(
    '<link rel="icon" href="/favicon.ico" sizes="32x32">',
    '<link rel="icon" href="/favicon.svg" type="image/svg+xml">',
    '<link rel="apple-touch-icon" href="/apple-touch-icon.png" sizes="180x180">',
    '<meta property="og:type" content="website">',
    '<meta property="og:site_name" content="zptah">',
    `<meta property="og:title" content="${esc(title)}">`,
    `<meta property="og:description" content="${esc(w.id === 'home' ? OG_DESCRIPTION : w.desc)}">`,
    `<meta property="og:url" content="${origin}${w.path}">`,
    `<meta property="og:image" content="${origin}/landing/og.jpg">`,
    '<meta property="og:image:type" content="image/jpeg">',
    '<meta property="og:image:width" content="1200">',
    '<meta property="og:image:height" content="630">',
    '<meta property="og:image:alt" content="zptah: felt plush Monos in a cozy desktop workshop">',
    '<meta name="twitter:card" content="summary_large_image">',
    `<meta name="twitter:title" content="${esc(title)}">`,
    `<meta name="twitter:description" content="${esc(OG_DESCRIPTION)}">`,
    `<meta name="twitter:image" content="${origin}/landing/og.jpg">`,
    `<link rel="preload" href="${IMG}/wallpaper.webp" as="image" type="image/webp" media="(min-width: 760px)">`,
    // The one web font (Nunito, SIL OFL 1.1, Latin subset, src/assets/fonts): preloaded so text does not reflow late.
    '<link rel="preload" href="/landing/fonts/nunito-latin.woff2" as="font" type="font/woff2" crossorigin>',
    '<link rel="stylesheet" href="/landing/os.css">',
    '<script src="/landing/js/boot.js"></script>',
  );
  return lines.join('\n');
}

/**
 * The landing page as an HTML string. `target` is `prod` (relative app links), `beta` or `preview` (absolute, noindex;
 * preview also has the live demo at /demo/). `site` is the origin of the host. `route` is one of ROUTES: the window it
 * opens with (the Workshop is open on every route on a desktop).
 */
export function renderPage(target = 'prod', site = SITE, route = '/', { stars = null } = {}) {
  const link = appLinks(target);
  const ctx = { link, demo: target === 'preview' };
  const current = WINDOWS.find((w) => w.path === route) || byId.home;
  const opened = new Set(['/', route]);
  const crew = CREW.map((c, i) => `<button class="mono crew" data-mono="${c.id}" data-name="${c.name}" style="--n:${i}" aria-label="${c.name}, the ${c.color} Mono: chat with ${c.name}"><img src="${IMG}/crew-${c.color}.webp" alt="" width="72" height="78" loading="lazy" decoding="async"></button>`).join('');
  const html = `<!doctype html>
<html lang="en">
<head>
${head(target, site, current)}
</head>
<body class="os" data-route="${current.id}">
${glyphSprite()}
<a class="skip" href="#win-${current.id}">Skip to the ${esc(current.title)} window</a>
<header class="menubar"><nav class="menus" aria-label="Main">${menus(link)}</nav>
<div class="status"><a class="st-gh" href="${REPO}" target="_blank" rel="noopener">${svg('star', 'ic sm')}${stars ? `Star · <b class="st-n" title="${stars.toLocaleString('en-US')} stars on GitHub">${fmtStars(stars)}</b>` : 'Star on GitHub'}</a><button class="st-btn" data-search-open aria-label="Search (Command K)">${svg('search', 'ic sm')}</button><span class="st-ic" aria-hidden="true">${svg('wifi', 'ic sm')}</span><span class="bat" aria-hidden="true"><i></i></span><time data-clock>Thu 10:24</time></div></header>
<main class="desk" id="desk">
<nav class="dicons left" aria-label="Desktop">${DESKTOP_LEFT.map((id) => iconLink(id, 'dicon')).join('')}</nav>
<nav class="dicons right" aria-label="More on the desktop">${DESKTOP_RIGHT.map((id) => iconLink(id, 'dicon')).join('')}</nav>
<div class="phone-top" aria-hidden="true"><span data-clock>10:24</span><span class="pt-r">${svg('wifi', 'ic sm')}<span class="bat"><i></i></span></span></div>
<section class="widget" aria-label="zptah"><div class="w-mono">${img('hero-wave', '', 96, 104, { lazy: false })}</div><div><b>zptah ${LATEST}</b><span>Your AI workshop</span><a class="btn pri sm" href="${RELEASES}/latest" data-celebrate="Download">Download</a></div></section>
<nav class="apps" aria-label="Apps">${PHONE_APPS.map((id) => iconLink(id, 'app')).join('')}</nav>
${WINDOWS.map((w) => win(w, opened.has(w.path), ctx)).join('\n')}
<div class="floor" aria-label="Monos"><button class="mono hero" data-mono="hero" data-name="Hero Mono" data-pose="idle" aria-label="Hero Mono: say hi and chat"><img src="${IMG}/hero-idle.webp" alt="" width="120" height="130" data-pose-img></button>${crew}</div>
<nav class="dock" aria-label="Dock">${DOCK.map((id) => `<a class="dk" href="${byId[id].path}" data-open="${id}" data-dock="${id}"><img src="${IMG}/${byId[id].icon}.webp" alt="" width="48" height="48"><span class="tip">${label(id)}</span><span class="sr-only">${label(id)}</span></a>`).join('')}<span class="dk-sep" aria-hidden="true"></span><a class="dk" href="/trash/" data-open="trash" data-dock="trash"><img src="${IMG}/icon-trash.webp" alt="" width="48" height="48"><span class="tip">Trash</span><span class="sr-only">Trash</span></a></nav>
</main>
<div class="ctx" role="menu" aria-label="Desktop" hidden data-ctx>
<button role="menuitem" data-ctx-act="new-mono">New Mono&hellip;</button><button role="menuitem" data-ctx-act="terminal">Open Terminal here</button><hr role="separator"><button role="menuitem" data-ctx-act="wall">Change wallpaper</button><button role="menuitem" data-ctx-act="tidy">Clean up icons</button><button role="menuitem" data-ctx-act="wake">Wake the Monos</button><hr role="separator"><button role="menuitem" data-ctx-act="about">About zptah</button></div>
<div class="spot" role="dialog" aria-modal="true" aria-label="Search" hidden data-spot><div class="spot-box"><label>${svg('search', 'ic')}<input type="search" placeholder="Search zptah: Monos, worktrees, docs&hellip;" aria-label="Search" data-spot-input></label><ul role="listbox" data-spot-list></ul></div></div>
<template id="spot-items">${[
    ...WINDOWS.map((w) => ({ t: w.title, k: 'Window', id: w.id, h: '' })),
    ...PRODUCTS.map((p) => ({ t: p.label, k: 'Product', id: 'product', h: `#${p.id}` })),
    ...DOCS.map((d) => ({ t: d.title, k: 'Docs', id: 'docs', h: `#${d.id}` })),
    ...CHANGELOG.map((r) => ({ t: `zptah ${r.v}`, k: 'Changelog', id: 'changelog', h: '' })),
  ]
    .map((s) => `<li role="option" data-open="${s.id}" data-hash="${s.h}"><span>${esc(s.t)}</span><small>${s.k}</small></li>`)
    .join('')}</template>
<div class="toasts" aria-live="polite" data-toasts></div>
<noscript><p class="nojs">Every window is a page of its own without script. <a href="${RELEASES}">Download zptah</a>.</p></noscript>
<script type="module" src="/landing/js/os.js"></script>
</body>
</html>
`;
  return html.replaceAll('__LOGIN__', link.login).replaceAll('__PRIVACY__', link.privacy);
}
