// The whole page: head (meta, OG, canonical), header, hero with the demo stage, feature rows, providers, install,
// footer. `renderPage` is pure: the build script passes the target (prod or beta) and writes the string.
import { APP_ICON, PROV } from '../data.mjs';
import { hic, ic, pm, sprite, tile } from '../icons.mjs';
import { desktop, flyout, lights } from './desktop.mjs';
import { CH, fileRows, reviewBody } from './diff.mjs';
import { feats } from './features.mjs';
import { phone } from './phone.mjs';
import { formatStars } from '../stars.mjs';

export const SITE = 'https://zptah.app';
export const BETA_SITE = 'https://beta.zptah.app';
const TITLE = 'zptah - every coding agent, one window';
const DESCRIPTION =
  'zptah is an open source native desktop app that runs Claude Code, Codex, Cursor and more as tabs and splits, and adds Monos: agents with memory, a personality and habits that drive sessions and workflows.';
const OG_DESCRIPTION = 'Run the coding agents you already use as tabs and splits, keep each task in its own worktree, and approve from your phone.';

export const chips = [
  ['Start a session', 'Pick any of 11 agents, type, send. Tool calls stream in as they run.'],
  ['Split panes', 'Drag a tab to an edge. Two agents side by side, both still working.'],
  ['Review changes', 'Open the diff stat, pick a file, and read the real diff before you commit.'],
  ['Inbox to session', 'Open a Linear, GitHub or Jira ticket as a new session in one click.'],
  ['Approve from your phone', 'Tap the push, then Allow once in the app. The desktop carries on.'],
];

const brew = 'brew install --cask hhoangg/zptah/zptah';
const copyBtn = (cls = '') =>
  `<div class="brew ${cls}"><code>$ ${brew}</code><button class="copy" data-copy="${brew}" aria-label="Copy install command">${hic('copy')}<span>Copy</span></button></div>`;

/** Providers named inline in the hero subheadline (the rest is counted from PROV). */
const HERO_PROV = ['claude', 'codex', 'cursor', 'grok'];
const heroSub = `Run ${HERO_PROV.map((id) => `<span class="hp">${pm(id)}<b>${PROV.find((p) => p.id === id).name}</b></span>`).join(', ')} and ${PROV.length - HERO_PROV.length} more as tabs and splits. Monos remember, keep habits, start sessions and run workflows for you.`;

const RELEASES = 'https://github.com/hhoangg/zptah/releases';
const REPO = 'https://github.com/hhoangg/zptah';

/** The builds the release page has (CLAUDE.md, "Releasing the native app"), by OS. */
export const DOWNLOADS = [
  ['mac', 'macOS', 'zptah.zip', 'Apple Silicon'],
  ['win', 'Windows', 'zptah-setup.exe', 'x64'],
  ['linux', 'Linux', 'zptah.AppImage', 'x86_64, any distro'],
  ['linux', 'Linux', 'zptah.deb', 'x86_64, Debian and Ubuntu'],
  ['linux', 'Linux', 'zptah.rpm', 'x86_64, Fedora and EL 10'],
];

/** Questions of the FAQ (plain text, no markup). Each answer is backed by code or docs, listed in the PR notes. */
export const FAQ = [
  ['Is zptah free?', 'Yes. zptah is open source under the MIT license and does not sell tokens. It drives the agent CLIs you already have, signed in with your own accounts and plans, so you pay your providers and nobody else.'],
  ['Where does my data live?', 'Your sessions and projects stay on your computer, or on the remote machine or cloud sandbox you choose to run them on. Remote control through the zptah.app relay is end-to-end encrypted, so the relay cannot read your sessions. Push notifications show a short preview unless you turn that off in the desktop settings. You sign in with a passkey, pair each device once, and can revoke any device at any time.'],
  ['Which agents does it support?', `${PROV.map((p) => p.name).join(', ')}. zptah uses the CLIs you have installed and signed in to, and disables the ones it cannot find with an install hint.`],
  ['Is it safe to let agents work on my machine?', 'Each session has an access mode: Read-only, Supervised (the default), Auto-accept edits, Auto or Full access. Supervised asks for your approval, though what is asked depends on the provider CLI. Each task can run in its own git worktree. Remote approvals are off until you turn them on, and a remote device cannot switch a coding session to Full access.'],
  ['Which operating systems does it run on?', 'The desktop app runs on macOS (Apple Silicon), Windows (x64) and Linux (x86_64, as AppImage, deb or rpm). The web app works in a browser, can be installed as a PWA, and controls the desktop you pair it with.'],
];

/** Where the web app lives for a target: relative on the official host, absolute on the beta host. */
export function appLinks(target) {
  const base = target === 'beta' ? SITE : '';
  return { login: `${base}/login`, register: `${base}/register`, privacy: `${base}/privacy` };
}

/** The data the demo script reads (JSON in a data block, so no inline script is needed). */
function demoData() {
  const changes = Object.fromEntries(Object.keys(CH).map((k) => [k, { n: CH[k].n, branch: CH[k].branch }]));
  const providers = Object.fromEntries(PROV.map((p) => [p.id, [p.tile[0], p.tile[1], p.mono ? 1 : 0, p.model]]));
  return JSON.stringify({ chips, changes, providers }).replace(/</g, '\\u003c');
}

/** Per-session file list and diff, cloned into the right panel and the review pane when the demo switches session. */
const changeTemplates = () =>
  Object.keys(CH)
    .map((k) => `<template id="chd-${k}-files">${fileRows(k)}</template><template id="chd-${k}-review">${reviewBody(k)}</template>`)
    .join('');

/** The GitHub button of the header; `stars` is a count or null (unknown: no number, no count in the label). */
function githubButton(stars) {
  const n = formatStars(stars);
  const label = n ? ` aria-label="GitHub, ${n} stars"` : '';
  return `<a class="gh" href="${REPO}"${label}>${ic('star')}GitHub${n ? `<span class="gh-n">${n}</span>` : ''}</a>`;
}

/**
 * The hero Download button. Without scripts it is a macOS link to the install section and the menu stays hidden. extras.js
 * reads `data-os` to pick the visitor's OS (label and link) and to hide that OS's rows in the other-builds menu.
 */
function downloadButton() {
  const rows = DOWNLOADS.map(([os, name, file, note]) => `<a class="dl-row" data-os="${os}" href="${RELEASES}"><b>${file}</b><em>${name}, ${note}</em>${hic('download')}</a>`).join('');
  return `<div class="dlb" id="dl"><a class="btn pri dl-main" id="dl-main" href="#install">${hic('download')}<span id="dl-label">Download for macOS</span></a><button class="btn pri dl-tg" id="dl-tg" type="button" aria-expanded="false" aria-controls="dl-menu" aria-label="Other downloads">${hic('chevron-down')}</button><div class="dl-menu" id="dl-menu" hidden><p class="dl-h">Other downloads</p>${rows}<a class="dl-all" href="${RELEASES}">All releases</a><p class="dl-brew">Homebrew: <code>${brew}</code></p></div></div>`;
}

function head(target, site) {
  const beta = target === 'beta';
  const origin = beta ? BETA_SITE : site;
  const lines = [
    '<meta charset="utf-8">',
    '<meta name="viewport" content="width=device-width,initial-scale=1">',
    '<meta name="zptah-page" content="landing">',
    `<title>${TITLE}</title>`,
    `<meta name="description" content="${DESCRIPTION}">`,
    '<meta name="theme-color" content="#0a0a0a">',
    '<meta name="color-scheme" content="dark">',
  ];
  if (beta) lines.push('<meta name="robots" content="noindex, nofollow">');
  else lines.push(`<link rel="canonical" href="${site}/">`);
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
    '<meta property="og:image:alt" content="The zptah desktop window running an agent session next to the zptah web app on a phone">',
    '<meta name="twitter:card" content="summary_large_image">',
    `<meta name="twitter:title" content="${TITLE}">`,
    `<meta name="twitter:description" content="${OG_DESCRIPTION}">`,
    `<meta name="twitter:image" content="${origin}/landing/og.png">`,
    '<link rel="stylesheet" href="/landing/landing.css">',
    '<script src="/landing/js/boot.js"></script>',
  );
  return lines.join('\n');
}

/**
 * The landing page as an HTML string. `target` is `prod` (relative app links) or `beta` (absolute, noindex). `site` is the
 * origin of the host that serves it (canonical, og:url, og:image): the RP_ORIGIN of the build, `https://zptah.app` officially.
 */
export function renderPage(target = 'prod', site = SITE, { stars = null } = {}) {
  const link = appLinks(target);
  const provFly = flyout('claude', 'Claude Opus 5').replace('class="fly"', 'class="fly big" id="provfly"');
  return `<!doctype html>
<html lang="en">
<head>
${head(target, site)}
</head>
<body>
${sprite()}
<header class="nav-top"><a class="logo" href="#top"><img src="${APP_ICON}" alt="" width="26" height="26"><b>zptah</b></a><nav><a href="#features">Features</a><a href="#providers">Providers</a><a href="#install">Install</a><a href="#faq">FAQ</a></nav>${githubButton(stars)}<div class="auth"><a class="signin" href="${link.login}">Sign in</a><a class="start" href="${link.register}">Get started</a></div></header>
<main id="top">
<section class="hero"><div class="wrap"><p class="plat">Available on <b>macOS</b> &middot; <b>Windows</b> &middot; <b>Linux</b> &middot; <b>Web/PWA</b></p><h1>Every coding agent. One window.<span class="h1b"> Monos to run them.</span></h1><p class="sub">${heroSub}</p>
<div class="cta"><div class="cta-btns">${downloadButton()}<a class="btn" href="${link.login}">${hic('globe')}Open web app</a></div><div class="fine"><span>Open source &middot; MIT &middot; does not sell tokens</span>${copyBtn('slim')}</div></div></div>
<div class="wrap wide"><div class="stage" id="stage" data-focus="desktop">
<div class="dcol"><div class="dwrap" id="dwrap"><div id="dw">${desktop}</div></div></div>
<div class="pcol"><div class="pwrap"><div class="phone"><div class="bezel">${phone}</div></div><div class="pcap">${hic('phone')}zptah.app on your phone</div></div></div>
<div class="curlayer" aria-hidden="true"><div id="cur"><svg width="22" height="26" viewBox="0 0 22 26"><path d="M1.5 1.5v18.2l4.7-4.4 3.1 7.3 3.3-1.4-3.1-7.2 6.6-.1z" fill="#fff" stroke="#111" stroke-width="1.5" stroke-linejoin="round"/></svg></div><div id="fing"><i></i></div><div id="ghost"></div></div></div>
<div class="ctrl" id="ctrl"><div class="chips" role="tablist">${chips.map((c, i) => `<button class="chip2${i === 0 ? ' on' : ''}" role="tab" data-i="${i}" aria-selected="${i === 0}"><span class="n">${i + 1}</span><span class="lb">${c[0]}</span><i class="pg"></i></button>`).join('')}</div>
<div class="capr"><p class="cap" id="cap" aria-live="polite"><b>${chips[0][0]}.</b> ${chips[0][1]}</p><button class="pp" id="pp" aria-label="Pause demo"><svg viewBox="0 0 24 24" class="ic"><path class="pa" d="M8 5v14M16 5v14" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"/><path class="pplay" d="M7 5l12 7-12 7z" fill="currentColor"/></svg><span>Pause</span></button></div></div>
</div></section>

<section class="sec" id="features"><div class="wrap"><h2 class="reveal">Built for people who run many agents</h2><p class="lead reveal">Everything the demo just did, plus the parts you meet on day two.</p>
${feats.map(([k, t, d, v, id, extra = ''], i) => `<article class="frow2 reveal-grp${i % 2 ? ' rev' : ''}"${id ? ` id="${id}"` : ''}><div class="ft"><span class="kick">${k}</span><h3>${t}</h3><p>${d}</p>${extra}</div><div class="fv">${v}</div></article>`).join('')}</div></section>

<section class="sec alt" id="providers"><div class="wrap"><div class="pgrid"><div class="ptxt"><h2>Eleven agents, one composer</h2><p class="lead">Pick the provider and model from the same menu the app uses. zptah drives the CLIs you already have installed and signed in to, so there are no tokens to buy from us. Missing CLIs are detected at startup and disabled with an install hint.</p><p class="hintp">Hover a provider on the rail.</p></div><div class="pfv">${provFly}</div></div></div></section>

<section class="sec" id="install"><div class="wrap"><h2>Get zptah</h2><p class="lead">macOS, Linux and Windows. Free and MIT licensed.</p>
<div class="igrid"><div class="term"><div class="tbar">${lights}<span>zsh</span></div><div class="tbody"><div class="tl1"><span class="tpr">~ %</span> <span class="tcmd">${brew}</span><button class="copy" data-copy="${brew}" aria-label="Copy install command">${hic('copy')}<span>Copy</span></button></div><div class="to">==&gt; Downloading zptah_aarch64.zip</div><div class="to">==&gt; Moving App 'zptah.app' to '/Applications/zptah.app'</div><div class="to ok">zptah was installed</div><div><span class="tpr">~ %</span> open -a zptah<i class="caret2"></i></div></div></div>
<div class="chooser"><div class="osw" role="tablist"><button class="os on" data-os="mac">${hic('download')}macOS</button><button class="os" data-os="linux">${hic('terminal')}Linux</button><button class="os" data-os="win">${hic('monitor')}Windows</button></div>
<div class="opanel on" data-os="mac"><p>Apple Silicon. Use brew (left) or download the zip.</p><a class="dl-row" href="${RELEASES}"><b>zptah.zip</b><em>macOS arm64</em>${hic('download')}</a></div>
<div class="opanel" data-os="linux"><p>x86_64. Pick the package your distro uses.</p><a class="dl-row" href="${RELEASES}"><b>zptah.AppImage</b><em>Any distro</em>${hic('download')}</a><a class="dl-row" href="${RELEASES}"><b>zptah.deb</b><em>Debian, Ubuntu</em>${hic('download')}</a><a class="dl-row" href="${RELEASES}"><b>zptah.rpm</b><em>Fedora, EL 10</em>${hic('download')}</a></div>
<div class="opanel" data-os="win"><p>x86_64 installer.</p><a class="dl-row" href="${RELEASES}"><b>zptah-setup.exe</b><em>Windows x64</em>${hic('download')}</a></div>
<a class="webrow" href="${link.login}">${hic('globe')}<span><b>Prefer the browser?</b> Open the web app at zptah.app, pair your desktop and use it from a phone.</span></a></div></div></div></section>
<section class="sec alt" id="faq"><div class="wrap faq-wrap"><h2 class="reveal">Questions, answered</h2><div class="faq">${FAQ.map(([q, a]) => `<details class="qa"><summary>${q}${ic('chevron-down', 'qchev')}</summary><p>${a}</p></details>`).join('')}</div></div></section>
</main>
<footer><div class="wrap fw"><div class="fl"><img src="${APP_ICON}" alt="" width="22" height="22"><b>zptah</b><span>MIT licensed</span></div><div class="fr"><a href="${REPO}">GitHub</a><a href="${RELEASES}">Releases</a><a href="${link.login}">Web app</a><a href="${link.privacy}">Privacy</a></div><p class="cr">Built on the work of the open source authors of the project zptah grew from. Thank you.</p></div></footer>
${changeTemplates()}
<script type="application/json" id="landing-data">${demoData()}</script>
<script type="module" src="/landing/js/main.js"></script>
</body>
</html>
`;
}
