// The demo of the REAL zptah apps, rebuilt in HTML: the native desktop app (GPUI; colors, sizes and labels from
// crates/zptah-base theme.rs and palettes.rs, zptah-conversation approvals.rs, monocode-core app_access.rs) and the
// planned native iPhone app (SwiftUI, hhoangg/zptah#212: ios/App/Sources/Views.swift). Only the static frame is here;
// js/demo.js scripts it with demo data (fake projects, Monos and sessions). Mono avatars are drawn from the app's own
// 8x8 sprites (crates/zptah-base/src/sprites.json) the way avatar.rs shades them.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'native');
const SPRITES = Object.fromEntries(JSON.parse(readFileSync(path.join(here, 'sprites.json'), 'utf8')).map((s) => [s.name, s]));

/** Demo Monos: id, name, the app sprite it wears, base color and its first message. Demo data only. */
export const DEMO_MONOS = [
  { id: 'hero', name: 'Hero Mono', sprite: 'invader', color: '#e2447a', status: 'Triaged 6 issues. 2 need you.' },
  { id: 'tess', name: 'Tess', sprite: 'frog', color: '#2bb3a3', status: 'Weekday triage at 9:00' },
  { id: 'vio', name: 'Vio', sprite: 'ghost', color: '#8a5cf2', status: 'Reviewing PR #212' },
  { id: 'sunny', name: 'Sunny', sprite: 'mushroom', color: '#e0a91b', status: 'Main is green again' },
  { id: 'blu', name: 'Blu', sprite: 'robot', color: '#4f8cff', status: '4 done, 2 waiting on you' },
  { id: 'moss', name: 'Moss', sprite: 'dino', color: '#39a85b', status: 'Two overnight runs finished' },
];

// ---- Pixel avatars (avatar.rs: one base color, rows shaded lighter at the top and darker at the bottom, dark eyes) ----

function hex(c) {
  const n = parseInt(c.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}
function shade([r, g, b], t) {
  const f = (v) => Math.round(t >= 0 ? v + (255 - v) * t : v * (1 + t));
  return `rgb(${f(r)},${f(g)},${f(b)})`;
}
/** An inline SVG of a Mono avatar: `sprite` from sprites.json, `color` its base color, `frame` rest or talk. */
export function avatar(sprite, color, size = 20, frame = 'rest', cls = 'av') {
  const s = SPRITES[sprite] || SPRITES.invader;
  const base = hex(color);
  const eyes = new Set((s.eyes[frame === 'talk' ? 1 : 0] || []).map(([x, y]) => `${x},${y}`));
  const rects = [];
  s[frame].forEach((row, y) =>
    [...row].forEach((ch, x) => {
      if (ch !== '#') return;
      const fill = eyes.has(`${x},${y}`) ? '#263331' : shade(base, 0.22 - y * 0.07);
      rects.push(`<rect x="${x}" y="${y}" width="1.02" height="1.02" fill="${fill}"/>`);
    }),
  );
  for (const e of eyes) {
    const [x, y] = e.split(',');
    if (s[frame][y][x] !== '#') rects.push(`<rect x="${x}" y="${y}" width="1" height="1" fill="#263331"/>`);
  }
  return `<svg class="${cls}" viewBox="0 0 8 8" width="${size}" height="${size}" shape-rendering="crispEdges" aria-hidden="true">${rects.join('')}</svg>`;
}

// ---- Provider glyphs, as one <symbol> sprite ----

const GLYPHS = { claude: 'claude', codex: 'codex-glyph', cursor: 'cursor', grok: 'grok', opencode: 'opencode' };
export function glyphSprite() {
  const symbols = Object.entries(GLYPHS).map(([id, file]) => {
    const svg = readFileSync(path.join(here, `${file}.svg`), 'utf8');
    const viewBox = svg.match(/viewBox="([^"]+)"/)[1];
    const inner = svg.replace(/^[\s\S]*?<svg[^>]*>/, '').replace(/<\/svg>\s*$/, '');
    return `<symbol id="g-${id}" viewBox="${viewBox}">${inner}</symbol>`;
  });
  return `<svg width="0" height="0" style="position:absolute" aria-hidden="true">${symbols.join('')}</svg>`;
}
export const glyph = (id, cls = 'pg') => `<svg class="${cls} pg-${id}" aria-hidden="true"><use href="#g-${id}"/></svg>`;

/** The models of the composer picker: provider, label. */
export const MODELS = [
  ['claude', 'Claude Opus 5'],
  ['codex', 'GPT-5.5 Codex'],
  ['cursor', 'Cursor Composer 2.5'],
  ['grok', 'Grok 4.6'],
  ['opencode', 'OpenCode Kimi K3'],
];
/** The access modes, exactly as in monocode-core/src/app_access.rs. */
export const ACCESS = [
  ['Read-only', 'Inspect without changing files'],
  ['Supervised', 'Ask before changes requiring approval'],
  ['Auto-accept edits', 'Allow file edits with approval for other actions'],
  ['Auto', 'Review approvals automatically'],
  ['Full access', 'Allow actions with full access'],
];

const I = {
  today: 'M12 7v5l3 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z',
  inbox: 'M3 13h5l1.5 3h5L16 13h5M5 5h14l2 8v6H3v-6z',
  notes: 'M6 3h9l4 4v14H6zM14 3v5h5M9 13h7M9 17h5',
  flow: 'M6 4v6m0 0a3 3 0 1 0 0 6 3 3 0 0 0 0-6zm0 6h7a3 3 0 0 0 3-3V4M16 14v6',
  plus: 'M12 5v14M5 12h14',
  branch: 'M6 3v12M18 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM18 9a9 9 0 0 1-9 9',
  side: 'M4 5h16v14H4zM9 5v14',
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zm9 16l-4.3-4.3',
  up: 'M12 19V5m-6 6l6-6 6 6',
  lock: 'M7 11V8a5 5 0 0 1 10 0v3M6 11h12v9H6z',
  chev: 'M6 9l6 6 6-6',
  gauge: 'M12 14l4-4M4 18a8 8 0 1 1 16 0',
  bolt: 'M13 3L5 14h6l-1 7 8-11h-6z',
  check: 'M5 12l4 4 10-10',
  folder: 'M3 7h6l2 2h10v10H3z',
  refresh: 'M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7',
  x: 'M6 6l12 12M18 6L6 18',
  layout: 'M4 5h16v14H4zM12 5v14',
  left: 'M15 6l-6 6 6 6',
  right: 'M9 6l6 6-6 6',
  grid: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
  diff: 'M12 4v8M8 8h8M8 18h8M5 3h14v18H5z',
  clock: 'M12 7v5l3 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z',
  dots: 'M5 12h.01M12 12h.01M19 12h.01',
  gear: 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM12 3v2.5M12 18.5V21M5.6 5.6l1.8 1.8M16.6 16.6l1.8 1.8M3 12h2.5M18.5 12H21M5.6 18.4l1.8-1.8M16.6 7.4l1.8-1.8',
  tasks: 'M4 5h16v14H4zM9.3 5v14M14.7 5v14',
  term: 'M4 5h16v14H4zM8 10l3 2-3 2M13 15h3',
  play: 'M8 5l11 7-11 7z',
  clip: 'M15 7l-6.5 6.5a2 2 0 0 0 2.8 2.8L18 9.6a4 4 0 0 0-5.7-5.7L5.6 10.6a6 6 0 0 0 8.5 8.5L20 13',
};
export const nic = (name, cls = 'ni') => `<svg class="${cls}" viewBox="0 0 24 24" aria-hidden="true"><path d="${I[name]}"/></svg>`;

const monoRow = (m, i) =>
  `<button class="za-mono" data-za-mono="${m.id}"${i === 0 ? ' aria-current="true"' : ''}>${avatar(m.sprite, m.color, 16)}<span>${m.name}</span><i class="za-live" data-za-mono-live hidden></i></button>`;

/** The title bar of the app window: traffic lights (window controls of the landing), sidebar toggle, tabs, panel icons. */
export function nativeTitlebar(lights) {
  // As in the app: the left part spans the sidebar (window controls, sidebar toggle, back and forward), then the tabs,
  // then the right panel switcher and the window tools.
  const rp = [['overview', 'grid', 'Overview'], ['changes', 'diff', 'Changes'], ['history', 'clock', 'History']]
    .map(([id, icon, label], i) => `<button class="za-ib" data-za-rp="${id}" aria-label="${label}" title="${label}" aria-pressed="${i === 0}">${nic(icon)}</button>`)
    .join('');
  return `<header class="tb za-tb" data-drag>
<div class="za-tb-l">${lights}<button class="za-ib" data-za-toggle aria-label="Toggle sidebar" title="Toggle sidebar">${nic('side')}</button><span class="za-sp"></span><button class="za-ib" data-za-back aria-label="Back" title="Back" disabled>${nic('left')}</button><button class="za-ib" data-za-fwd aria-label="Forward" title="Forward" disabled>${nic('right')}</button></div>
<h2 id="wt-chat" class="sr-only">zptah</h2>
<div class="za-tabs" role="tablist" aria-label="Open tabs" data-za-tabs></div><button class="za-ib" data-za-newsession aria-label="New tab" title="New tab (⌘T)">${nic('plus')}</button>
<div class="za-tb-r"><span class="za-diffpill" title="Lines changed in this project today"><i class="add">+5</i> <i class="del">-1</i></span><div class="za-seg" role="group" aria-label="Right panel">${rp}</div><button class="za-ib" data-search-open aria-label="Search" title="Search (⌘K)">${nic('search')}</button><button class="za-ib" data-za-panel aria-label="Toggle right panel" title="Toggle right panel" aria-pressed="true">${nic('layout')}</button></div><a class="home-btn" href="/" data-act="close">‹ Home</a></header>`;
}

const menu = (id, items) =>
  `<div class="za-menu" role="menu" data-za-menu-pop="${id}" hidden>${items
    .map((it) => (it === '-' ? '<hr>' : `<button role="menuitem" data-za-cmd="${it[0]}">${it[1]}${it[2] ? `<kbd>${it[2]}</kbd>` : ''}</button>`))
    .join('')}</div>`;

/** The native desktop app window body (light theme). */
export function nativeApp() {
  return `<div class="za" data-za>
<aside class="za-side" aria-label="zptah sidebar">
  <div class="za-proj"><button class="za-projbtn" data-za-menu="proj" aria-haspopup="menu" aria-expanded="false"><span class="za-tile">${avatar('invader', '#e2447a', 14)}</span><b data-za-projname>acme-web</b>${nic('chev', 'ni xs')}</button><span class="za-sp"></span><button class="za-ib" data-search-open aria-label="Search" title="Search (⌘K)">${nic('search')}</button><button class="za-ib" data-za-menu="more" aria-label="Project actions" aria-haspopup="menu" aria-expanded="false">${nic('dots')}</button>
  ${menu('proj', [['proj:acme-web', '<span class="za-ck" aria-hidden="true">✓</span>acme-web'], ['proj:docs-site', '<span class="za-ck" aria-hidden="true"></span>docs-site'], ['proj:mobile-app', '<span class="za-ck" aria-hidden="true"></span>mobile-app'], '-', ['addproj', 'Add project…']])}
  ${menu('more', [['new', 'New session', '⌘T'], ['note', 'New note'], ['refresh', 'Refresh sessions'], '-', ['settings', 'Project settings…']])}</div>
  <nav class="za-views" aria-label="Views">
    <button data-za-view="today">${nic('today')}Today</button>
    <button data-za-newsession>${nic('plus')}New<kbd>⌘T</kbd></button>
    <button data-za-view="inbox">${nic('inbox')}Inbox<span class="za-count" data-za-count="inbox">3</span></button>
    <button data-za-view="tasks">${nic('tasks')}Tasks<span class="za-count" data-za-count="tasks">2</span></button>
    <button data-za-view="notes">${nic('notes')}Notes<span class="za-count" data-za-count="notes">2</span></button>
    <button data-za-view="workflows">${nic('flow')}Workflows</button>
  </nav>
  <p class="za-label">Monos <button class="za-ib sm" data-za-newmono aria-label="New mono">${nic('plus')}</button></p>
  <div class="za-monos">${DEMO_MONOS.map(monoRow).join('')}</div>
  <p class="za-label">Sessions</p>
  <div class="za-sessions" data-za-sessions></div>
  <div class="za-foot"><button class="za-ib" data-za-view="settings" aria-label="Settings" title="Settings">${nic('gear')}</button><button class="za-footbar" data-za-open="mono:hero" aria-label="Chat with Hero Mono" title="Hero Mono">${avatar('invader', '#e2447a', 12)}</button></div>
</aside>
<section class="za-main">
  <div class="za-pane" data-za-pane>
    <div class="za-scroll" data-za-scroll><div class="za-col" data-za-transcript aria-live="polite"></div></div>
    <div class="za-dock">
      <div class="za-suggest" data-za-suggest></div>
      <div class="za-approval" data-za-approval hidden></div>
      <form class="za-composer" data-za-composer>
        <div class="za-attached" data-za-attached hidden></div>
        <textarea rows="2" placeholder="Message Hero Mono" aria-label="Message" data-za-input></textarea>
        <div class="za-c-foot">
          <button type="button" class="za-chip icon" aria-label="Attach a file" data-za-attach>${nic('plus')}</button>
          <div class="za-pick"><button type="button" class="za-chip" aria-haspopup="listbox" aria-expanded="false" data-za-pick="model">${glyph('claude')}<span data-za-model>Claude Opus 5</span><small data-za-effort>High</small>${nic('chev', 'ni xs')}</button>
            <ul class="za-pop up" role="listbox" aria-label="Model" hidden>${MODELS.map(([p, n], i) => `<li role="option" tabindex="-1" aria-selected="${i === 0}" data-val="${n}" data-prov="${p}">${glyph(p)}${n}</li>`).join('')}</ul></div>
          <div class="za-pick"><button type="button" class="za-chip" aria-haspopup="listbox" aria-expanded="false" data-za-pick="access">${nic('lock')}<span data-za-access>Supervised</span>${nic('chev', 'ni xs')}</button>
            <ul class="za-pop wide up" role="listbox" aria-label="Access" hidden>${ACCESS.map(([n, d]) => `<li role="option" tabindex="-1" aria-selected="${n === 'Supervised'}" data-val="${n}"><b>${n}</b><small>${d}</small></li>`).join('')}</ul></div>
          <span class="za-sp"></span>
          <button type="submit" class="za-send" aria-label="Send">${nic('up')}</button>
        </div>
      </form>
      <div class="za-under" data-za-under><button type="button" class="za-under-b" data-za-act="wt">${nic('folder')}Worktree</button><button type="button" class="za-under-b" data-za-act="branch" title="Copy branch name">${nic('branch')}<span data-za-branch>main</span></button></div>
    </div>
    <div class="za-termd" data-za-termd hidden><div class="za-termh">${nic('term')}<b>Terminal</b><span class="za-sp"></span><button type="button" class="za-ib sm" data-za-act="term" aria-label="Close terminal">${nic('x')}</button></div><pre class="za-termo" data-za-termout aria-live="polite"></pre><form class="za-termf" data-za-termform><span aria-hidden="true">$</span><input data-za-termin aria-label="Terminal command" autocomplete="off" spellcheck="false" placeholder="try: help, git status, pnpm test"></form></div>
  </div>
  <aside class="za-right" data-za-right aria-label="Mono overview"></aside>
</section>
<footer class="za-status"><button type="button" class="za-stbtn" data-za-act="conn"><span class="za-ok"></span>zptah.app connected</button><span class="za-sp"></span><span class="za-actwrap"><button type="button" class="za-stbtn" data-za-menu="actions" aria-haspopup="menu" aria-expanded="false">${nic('play', 'ni xs')}Actions${nic('chev', 'ni xs')}</button>${menu('actions', [['act:test', 'Run tests'], ['act:commit', 'Commit changes'], ['act:pr', 'Open pull request']])}</span><button type="button" class="za-stbtn" data-za-act="term">${nic('term', 'ni xs')}Terminal</button></footer>
</div>`;
}

/** The planned iPhone app (hhoangg/zptah#212): a navigation stack of plain SwiftUI screens, system blue, no tab bar. */
export function iosApp() {
  const desktops = `<div class="ios-list"><p class="ios-sec">Desktops</p><div class="ios-group">
<button class="ios-row" data-ios-go="desktop"><span class="ios-dot on"></span><span class="ios-row-t"><b>MacBook Pro</b><small>macOS</small></span><span class="ios-chev">›</span></button>
<button class="ios-row" data-ios-go="desktop-off"><span class="ios-dot"></span><span class="ios-row-t"><b>build-box</b><small>Linux</small></span><span class="ios-chev">›</span></button></div></div>`;
  return `<div class="ios" data-ios>
<div class="ios-status" aria-hidden="true"><span data-clock-ios>9:41</span><span class="ios-island"></span><span class="ios-st-r">●●● ▮</span></div>
<div class="ios-stack" data-ios-stack>
  <section class="ios-screen" data-ios-screen="signin">
    <div class="ios-signin"><svg class="ios-sym" viewBox="0 0 24 24" aria-hidden="true"><path d="M3 4h18v12H3zM9 20h6M12 16v4"/></svg><h3>zptah</h3><p>Sign in with the passkey of your zptah account at zptah.app.</p>
    <button class="ios-btn fill" data-ios-signin>\u{1F511} Sign in with passkey</button><small class="ios-fine">Demo: no account is used.</small></div>
  </section>
  <section class="ios-screen" data-ios-screen="desktops" hidden>
    <header class="ios-nav large"><span></span><button class="ios-gear" aria-label="Settings" data-ios-go="settings">⚙︎</button><h3>zptah</h3></header>${desktops}
  </section>
  <section class="ios-screen" data-ios-screen="desktop" hidden>
    <header class="ios-nav"><button class="ios-back" data-ios-back>‹ zptah</button><b>MacBook Pro</b><span></span></header>
    <div class="ios-banner" data-ios-banner hidden></div>
    <div class="ios-segwrap"><div class="ios-seg" role="tablist" aria-label="Show"><button role="tab" aria-selected="true" data-ios-seg="monos">Monos</button><button role="tab" aria-selected="false" data-ios-seg="sessions">Sessions</button></div></div>
    <div class="ios-group" data-ios-list="monos">${DEMO_MONOS.map((m) => `<button class="ios-row" data-ios-chat="mono:${m.id}">${avatar(m.sprite, m.color, 26, 'rest', 'av ios-av')}<span class="ios-row-t"><b>${m.name}</b><small data-ios-mono-status="${m.id}">${m.status}</small></span><span class="ios-chev">›</span></button>`).join('')}</div>
    <div class="ios-group" data-ios-list="sessions" hidden></div>
  </section>
  <section class="ios-screen" data-ios-screen="chat" hidden>
    <header class="ios-nav"><button class="ios-back" data-ios-back>‹ MacBook Pro</button><b data-ios-title>Hero Mono</b><span></span></header>
    <div class="ios-banner" data-ios-banner2 hidden></div>
    <div class="ios-chat" data-ios-chat-body aria-live="polite"></div>
    <div class="ios-approval" data-ios-approval hidden></div>
    <form class="ios-composer" data-ios-composer><textarea rows="1" placeholder="Message" aria-label="Message" data-ios-input></textarea><button class="ios-send" aria-label="Send">↑</button></form>
  </section>
  <section class="ios-screen" data-ios-screen="settings" hidden>
    <header class="ios-nav"><span></span><b>Settings</b><button class="ios-back r" data-ios-back>Done</button></header>
    <div class="ios-list"><p class="ios-sec">Notifications</p><div class="ios-group"><label class="ios-row"><span class="ios-row-t"><b>Keep running in background</b></span><input type="checkbox" class="ios-tog" checked></label><label class="ios-row"><span class="ios-row-t"><b>Notify when a turn finishes</b></span><input type="checkbox" class="ios-tog" checked></label></div>
    <p class="ios-sec">This device</p><div class="ios-group"><button class="ios-row" data-ios-copy="D3M0 F1N6"><span class="ios-row-t"><b>Fingerprint</b><small>Tap to copy</small></span><small class="ios-mono">D3M0 F1N6</small></button><button class="ios-row danger" data-ios-signout>Sign out</button></div></div>
  </section>
</div>
<div class="ios-push" data-ios-push hidden></div>
</div>`;
}
