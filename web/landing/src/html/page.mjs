// The zptah OS landing page: a bright pixel-art desktop with a menu bar, desktop icons, windows that open, close,
// minimize and drag, and Monos walking on the floor. Every window has its own path (WINDOWS[].path); the build writes
// one copy of the page per path with that window open, so a deep link works without script, and the script
// (js/os.js) turns the links into a window manager with history. `renderPage` is pure.
import { APP_ICON, PROV } from '../data.mjs';

export const SITE = 'https://zptah.app';
export const BETA_SITE = 'https://beta.zptah.app';
const TITLE = 'zptah OS - your AI workshop';
const DESCRIPTION =
  'zptah is an open source native desktop app that runs Claude Code, Codex, Cursor and more side by side, each task in its own worktree and sandbox, with Monos that keep watch and ping your phone.';
const OG_DESCRIPTION = 'Run the coding agents you already use side by side, each task in its own worktree, with Monos that keep watch.';

const RELEASES = 'https://github.com/hhoangg/zptah/releases';
const REPO = 'https://github.com/hhoangg/zptah';
const DOCS = `${REPO}#readme`;
const BREW = 'brew install --cask hhoangg/zptah/zptah';

/** Where the web app lives for a target: relative on the official host, absolute everywhere else. */
export function appLinks(target) {
  const base = target === 'prod' ? '' : SITE;
  return { login: `${base}/login`, register: `${base}/register`, privacy: `${base}/privacy` };
}

/** Index of each icon in assets/os/icons.png (24x24 cells, drawn by tools/sprites.py). */
const ICON = { folder: 0, terminal: 1, docs: 2, trash: 3, download: 4, changelog: 5, product: 6, chat: 7, about: 8 };
const icon = (name, cls = 'pi') => `<span class="${cls}" style="--i:${ICON[name]}" aria-hidden="true"></span>`;

/**
 * The windows. `path` is the URL that opens it (also a directory of its own in the build output), `icon` its
 * desktop and home screen icon, `w` its width on a desktop and `x`/`y` where it opens (in % of the desktop, and px).
 */
export const WINDOWS = [
  { id: 'workshop', title: 'Workshop', path: '/', icon: 'product', w: 860, x: 12, y: 36 },
  { id: 'product', title: 'Product', path: '/product/', icon: 'product', w: 700, x: 22, y: 64 },
  { id: 'projects', title: 'Projects', path: '/projects/', icon: 'folder', w: 620, x: 18, y: 90 },
  { id: 'terminal', title: 'Terminal', path: '/terminal/', icon: 'terminal', w: 640, x: 40, y: 70 },
  { id: 'docs', title: 'Docs', path: '/docs/', icon: 'docs', w: 600, x: 30, y: 56 },
  { id: 'changelog', title: 'Changelog', path: '/changelog/', icon: 'changelog', w: 560, x: 46, y: 48 },
  { id: 'download', title: 'Download', path: '/download/', icon: 'download', w: 600, x: 34, y: 80 },
  { id: 'trash', title: 'Trash', path: '/trash/', icon: 'trash', w: 520, x: 52, y: 110 },
  { id: 'chat', title: 'Chat with Mono', path: '/chat/', icon: 'chat', w: 1000, x: 20, y: 24 },
  { id: 'about', title: 'About zptah OS', path: '/about/', icon: 'about', w: 420, x: 38, y: 120 },
];
export const ROUTES = WINDOWS.map((w) => w.path);

/** The desktop icons (left column) and the home screen apps on a phone, in order. */
const DESKTOP_ICONS = ['projects', 'terminal', 'docs', 'changelog', 'download', 'trash'];
const PHONE_APPS = ['product', 'projects', 'terminal', 'docs', 'changelog', 'download', 'trash', 'about'];
const DOCK = ['chat', 'terminal', 'download', 'docs'];

/** The crew walking on the floor: name, color word (for the label) and what it carries. */
export const CREW = [
  ['Tess', 'teal', 'a cursor'],
  ['Vio', 'purple', 'a code tile'],
  ['Sunny', 'yellow', 'a wrench'],
  ['Blu', 'blue', 'a checklist'],
  ['Moss', 'green', 'a coffee'],
];

const lights = (title) =>
  `<div class="lights"><button class="lt close" data-act="close" aria-label="Close ${title}"></button><button class="lt min" data-act="min" aria-label="Minimize ${title}"></button><button class="lt zoom" data-act="zoom" aria-label="Zoom ${title}"></button></div>`;

const copyRow = `<div class="brew"><code>$ ${BREW}</code><button class="btn sm" data-copy="${BREW}">Copy</button></div>`;

function workshop() {
  return `<div class="hero"><div class="hero-txt"><p class="kick">zptah OS 1.0 &middot; open source &middot; MIT</p><h1 id="hero-h">Your AI<br>workshop.</h1>
<p class="lede">Claude Code, Codex, Cursor and 8 more agents, side by side. Every task gets its own worktree and sandbox, and a Mono keeps watch so you can step away.</p>
<div class="ctas"><a class="btn big pri" href="${RELEASES}" data-celebrate="download"><span class="dl" aria-hidden="true"></span>Download for Mac</a><a class="btn" href="/chat/" data-open="chat">Talk to a Mono</a></div>
<p class="small">Apple Silicon. Also on <a href="/download/" data-open="download">Linux and Windows</a>, or in your browser.</p></div></div>`;
}

function product() {
  const feats = [
    ['Tabs and splits', 'Every agent you have signed in to, as tabs. Drag one to an edge and two agents work side by side.'],
    ['A worktree per task', 'Each session gets its own branch and folder, so agents never step on each other or on you.'],
    ['Sandboxes', 'Run builds and tests in a throwaway box. Your laptop stays clean, the logs stay readable.'],
    ['Diff review', 'Read the real diff, file by file, before anything is committed or pushed.'],
    ['Monos', 'Small helpers that start sessions for you, check on them, and tell you when one needs a decision.'],
    ['Your phone', 'Approve a command or answer a Mono from zptah.app on your phone, over the internet, end-to-end encrypted.'],
  ];
  return `<p class="lede">One native window for every coding agent you use. zptah never sells tokens: it drives the CLIs you already pay for.</p>
<ul class="feats">${feats.map(([t, d], i) => `<li style="--c:var(--c${i % 6})"><b>${t}</b><span>${d}</span></li>`).join('')}</ul>
<h3>Agents</h3><ul class="chips">${PROV.map((p) => `<li>${p.name}</li>`).join('')}</ul>`;
}

function projects() {
  const rows = [
    ['acme-web', 'fix/empty-body', 'Claude Code', 'running', 'Tess'],
    ['acme-web', 'feat/webhook-retries', 'Codex', 'needs you', 'Blu'],
    ['payments-api', 'chore/bump-node-22', 'Cursor', 'done', 'Sunny'],
    ['mobile-app', 'fix/flaky-sync-test', 'OpenCode', 'running', 'Vio'],
    ['docs-site', 'docs/quick-start', 'Claude Code', 'done', 'Moss'],
  ];
  return `<p class="note">Demo data. Each row is a session in its own worktree, watched by a Mono.</p>
<table class="ptable"><thead><tr><th scope="col">Project</th><th scope="col">Worktree</th><th scope="col">Agent</th><th scope="col">State</th><th scope="col">Mono</th></tr></thead><tbody>
${rows.map(([p, b, a, s, m]) => `<tr><td>${icon('folder', 'pi sm')}${p}</td><td><code>${b}</code></td><td>${a}</td><td><span class="st st-${s.replace(' ', '-')}">${s}</span></td><td>${m}</td></tr>`).join('')}
</tbody></table>`;
}

function terminal() {
  return `<div class="term" data-term><div class="term-bar"><span>sbx-7f3a &middot; acme-web &middot; fix/empty-body</span><button class="btn sm" data-replay>Run again</button></div><pre class="term-out" aria-live="off" data-term-out>$ zptah sandbox up acme-web --branch fix/empty-body</pre><p class="sr-only" aria-live="polite" data-term-status></p></div>`;
}

function docs() {
  const steps = [
    ['Install', `Download the app, or run <code>${BREW}</code>.`],
    ['Sign in to your agents', 'zptah finds the CLIs you already have (claude, codex, cursor-agent and more). Missing ones get an install hint.'],
    ['Open a project', 'Pick a folder. Start a session: zptah makes a worktree for it and streams the agent as it works.'],
    ['Meet your Monos', 'Ask a Mono for something in plain words. It starts the session, watches it, and asks you before anything risky.'],
    ['Pair your phone', 'Open zptah.app on your phone and scan the code. Approvals and Mono chats follow you.'],
  ];
  return `<ol class="steps">${steps.map(([t, d]) => `<li><b>${t}</b><span>${d}</span></li>`).join('')}</ol><p><a class="btn" href="${DOCS}">Read the full docs on GitHub</a></p>`;
}

function changelog() {
  const entries = [
    ['Dec 2026', 'One-click Mono actions', 'Run a Mono action from the desktop or the phone, without typing.'],
    ['Dec 2026', 'Push to the home screen app', 'Web push now reaches the installed phone app, Mono chats included.'],
    ['Dec 2026', 'Session folders on the web', 'See and edit which folders a desktop session can use, from the browser.'],
    ['Nov 2026', 'Mono emoji and fresh starts', 'Give a Mono an emoji, or reset its conversation from the web.'],
    ['Nov 2026', 'Hello, zptah', 'Monoptah moved to its new name. Same app, more Monos.'],
  ];
  return `<ul class="log">${entries.map(([d, t, s]) => `<li><time>${d}</time><b>${t}</b><span>${s}</span></li>`).join('')}</ul><p><a class="btn" href="${RELEASES}">All releases</a></p>`;
}

function download(link) {
  return `<div class="dlgrid"><a class="dlcard pri" href="${RELEASES}" data-celebrate="download">${icon('download', 'pi lg')}<b>macOS</b><span>Apple Silicon (arm64)</span></a><a class="dlcard" href="${RELEASES}">${icon('terminal', 'pi lg')}<b>Linux</b><span>AppImage, deb, rpm</span></a><a class="dlcard" href="${RELEASES}">${icon('folder', 'pi lg')}<b>Windows</b><span>x64 installer</span></a></div>
${copyRow}
<div class="price"><h3>Pricing</h3><p><b class="big-price">Free.</b> MIT licensed, no account needed for the app. zptah never sells tokens: bring the agent subscriptions you already have.</p><p>Want your desktop on your phone? <a href="${link.login}">Open the web app</a> and pair it.</p></div>`;
}

function trash() {
  return `<ul class="trash" data-trash><li>${icon('folder', 'pi sm')}<b>Monoptah (Tauri).app</b><span>Idled at 600 MB. Rewritten as a native app. Rest well, little WebView.</span></li><li>${icon('docs', 'pi sm')}<b>node_modules</b><span>Size: yes.</span></li><li>${icon('docs', 'pi sm')}<b>works-on-my-machine.txt</b><span>Replaced by sandboxes.</span></li></ul>
<p class="trash-msg" aria-live="polite" data-trash-msg></p>
<div class="row"><button class="btn" data-trash-restore>Put Back</button><button class="btn pri" data-trash-empty>Empty Trash</button></div>`;
}

function chat(demo) {
  const body = demo
    ? `<div class="chat-frame" data-chat-frame><p class="chat-ph">Waking up the Mono...</p></div>`
    : `<div class="chat-frame"><p class="chat-ph">The live demo runs on the preview build. <a href="/download/" data-open="download">Get the app</a> to meet the real Monos.</p></div>`;
  return `<div class="chat-head"><span class="chat-who" data-chat-who>Hero Mono</span><div class="tabs" role="tablist" aria-label="Demo scenes"><button role="tab" aria-selected="true" data-scene="mono">Mono chat</button><button role="tab" aria-selected="false" data-scene="session">Session</button><button role="tab" aria-selected="false" data-scene="approval">Approval</button></div></div>
<p class="note">Live demo: the real web app against a scripted desktop in your browser. Demo data only, nothing leaves this page.</p>${body}`;
}

function about(link) {
  return `<div class="about">${icon('about', 'pi lg')}<p><b>zptah OS 1.0</b></p><p>A desktop for the agents that work for you. This site is a playful tour of zptah; the real app is a fast native window.</p><p>Built with pixels and no framework. Monos drawn on a 64 by 64 grid.</p><p><a href="${REPO}">Source on GitHub</a> &middot; <a href="${link.privacy}">Privacy</a></p></div>`;
}

const BODY = { workshop, product, projects, terminal, docs, changelog, download, trash, chat, about };

function win(w, open, ctx) {
  return `<section class="win" id="win-${w.id}" data-win="${w.id}" data-path="${w.path}" role="dialog" aria-labelledby="wt-${w.id}" tabindex="-1" style="--ww:${w.w}px;--wx:${w.x}%;--wy:${w.y}px"${open ? '' : ' hidden'}>
<header class="tb" data-drag>${lights(w.title)}<h2 id="wt-${w.id}">${w.title}</h2><a class="home-btn" href="/" data-act="close" aria-label="Back to the home screen">Home</a></header>
<div class="wb">${BODY[w.id](ctx.link, ctx.demo)}</div></section>`;
}

const byId = Object.fromEntries(WINDOWS.map((w) => [w.id, w]));
const appLink = (id, cls) => `<a class="${cls}" href="${byId[id].path}" data-open="${id}">${icon(byId[id].icon, 'pi')}<span>${id === 'chat' ? 'Monos' : id === 'about' ? 'About' : byId[id].title}</span></a>`;

function head(target, site, route) {
  const robots = target !== 'prod';
  const origin = target === 'beta' ? BETA_SITE : site;
  const lines = [
    '<meta charset="utf-8">',
    '<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">',
    '<meta name="zptah-page" content="landing">',
    `<title>${TITLE}</title>`,
    `<meta name="description" content="${DESCRIPTION}">`,
    '<meta name="theme-color" content="#FFF6DC">',
    '<meta name="color-scheme" content="light">',
  ];
  if (robots) lines.push('<meta name="robots" content="noindex, nofollow">');
  else lines.push(`<link rel="canonical" href="${site}${route}">`);
  lines.push(
    '<link rel="icon" href="/favicon.ico" sizes="32x32">',
    '<link rel="icon" href="/favicon.svg" type="image/svg+xml">',
    '<link rel="apple-touch-icon" href="/apple-touch-icon.png" sizes="180x180">',
    '<meta property="og:type" content="website">',
    '<meta property="og:site_name" content="zptah">',
    `<meta property="og:title" content="${TITLE}">`,
    `<meta property="og:description" content="${OG_DESCRIPTION}">`,
    `<meta property="og:url" content="${origin}/">`,
    `<meta property="og:image" content="${origin}/landing/og.png">`,
    '<meta property="og:image:type" content="image/png">',
    '<meta property="og:image:width" content="1200">',
    '<meta property="og:image:height" content="630">',
    '<meta property="og:image:alt" content="zptah OS: a pixel desktop with the Workshop window and Monos">',
    '<meta name="twitter:card" content="summary_large_image">',
    `<meta name="twitter:title" content="${TITLE}">`,
    `<meta name="twitter:description" content="${OG_DESCRIPTION}">`,
    `<meta name="twitter:image" content="${origin}/landing/og.png">`,
    '<link rel="preload" href="/landing/os/pixelify-700.woff2" as="font" type="font/woff2" crossorigin>',
    '<link rel="preload" href="/landing/os/vt323.woff2" as="font" type="font/woff2" crossorigin>',
    '<link rel="stylesheet" href="/landing/os.css">',
    '<script src="/landing/js/boot.js"></script>',
  );
  return lines.join('\n');
}

/**
 * The landing page as an HTML string. `target` is `prod` (relative app links), `beta` or `preview` (absolute, noindex;
 * preview also has the live demo at /demo/). `site` is the origin of the host that serves it. `route` is one of ROUTES:
 * the window it opens with (the Workshop is open on every route).
 */
export function renderPage(target = 'prod', site = SITE, route = '/') {
  const link = appLinks(target);
  const ctx = { link, demo: target === 'preview' };
  const open = new Set(['/', route]);
  const crew = CREW.map(([name, color, tool], i) => `<button class="mono crew" data-mono="${name}" style="--n:${i}" aria-label="${name}, the ${color} Mono carrying ${tool}: chat"><span class="spr" aria-hidden="true"></span></button>`).join('');
  return `<!doctype html>
<html lang="en">
<head>
${head(target, site, route)}
</head>
<body class="os" data-demo="${ctx.demo ? '1' : '0'}">
<a class="skip" href="#win-workshop">Skip to the Workshop</a>
<header class="menubar"><nav class="menus" aria-label="Main"><div class="sysmenu"><button class="logo" aria-haspopup="true" aria-expanded="false" aria-controls="sys-menu" data-sysmenu><img src="${APP_ICON}" alt="" width="18" height="18"><b>zptah OS</b></button>
<ul class="dropdown" id="sys-menu" role="menu" hidden><li role="none"><a role="menuitem" href="/about/" data-open="about">About zptah OS</a></li><li role="none"><button role="menuitem" data-wake>Wake the Monos</button></li><li role="none"><button role="menuitem" data-closeall>Close all windows</button></li><li role="none"><a role="menuitem" href="${link.login}">Open the web app</a></li><li role="none"><a role="menuitem" href="${REPO}">GitHub</a></li></ul></div>
<a href="/product/" data-open="product">Product</a><a href="/docs/" data-open="docs">Docs</a><a href="/download/" data-open="download">Download</a><a href="/changelog/" data-open="changelog">Changelog</a></nav>
<div class="status"><span class="sig" aria-hidden="true"></span><span class="bat" aria-hidden="true"></span><time data-clock>10:24 AM</time></div></header>
<main class="desk" id="desk">
<nav class="dicons" aria-label="Desktop">${DESKTOP_ICONS.map((id) => appLink(id, 'dicon')).join('')}</nav>
<nav class="apps" aria-label="Apps">${PHONE_APPS.map((id) => appLink(id, 'app')).join('')}</nav>
${WINDOWS.map((w) => win(w, open.has(w.path), ctx)).join('\n')}
<div class="floor"><div class="minis" aria-label="Minimized windows" data-minis></div>
<button class="mono hero" data-mono="Hero Mono" data-pose="idle" aria-label="Hero Mono: say hi and chat"><span class="spr" aria-hidden="true"></span></button>${crew}</div>
<nav class="dock" aria-label="Dock">${DOCK.map((id) => appLink(id, 'app')).join('')}</nav>
</main>
<div class="toasts" aria-live="polite" data-toasts></div>
<noscript><p class="nojs">The windows open as pages without script. <a href="${RELEASES}">Download zptah</a>.</p></noscript>
<script type="module" src="/landing/js/os.js"></script>
</body>
</html>
`;
}
