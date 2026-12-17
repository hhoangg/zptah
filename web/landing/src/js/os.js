// zptah OS v3: window manager, router, menu bar, context menu, search, dock, notifications, terminal and live demo.
// The page works as plain links without this script (every window path is a page of its own); with it, links open
// windows in place and the URL follows the window on top, so deep links and the back button work.
import { $, $$, el } from './dom.js';
import { initMonos } from './monos.js';

const IMG = '/landing/v3';
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const phone = matchMedia('(max-width: 759px)');
const desk = $('#desk');
const wins = new Map($$('.win').map((w) => [w.dataset.win, w]));
const byPath = new Map([...wins.values()].map((w) => [w.dataset.path, w.dataset.win]));
const dock = $('.dock');
let z = 20;
let booted = false;
let monos = null;

// ---- Windows ----

const isOpen = (w) => !w.hidden;
const openOnes = () => [...wins.values()].filter(isOpen).sort((a, b) => Number(b.style.zIndex || 0) - Number(a.style.zIndex || 0));
const topWin = () => openOnes()[0] || null;
const animate = (w, cls, ms) => new Promise((done) => {
  if (reduced.matches || phone.matches) return done();
  w.classList.add(cls);
  setTimeout(() => (w.classList.remove(cls), done()), ms);
});

/** On a desktop a window gets pixel bounds from its CSS hints once, kept inside the desk. */
function place(w) {
  if (phone.matches || w.dataset.placed) return;
  const r = desk.getBoundingClientRect();
  const x = (parseFloat(getComputedStyle(w).getPropertyValue('--wx')) / 100) * r.width;
  const side = r.width > 1180 ? 120 : 116;
  w.style.left = `${Math.round(Math.max(side, Math.min(x, r.width - w.offsetWidth - side)))}px`;
  w.style.top = `${Math.round(Math.max(8, Math.min(w.offsetTop, r.height - w.offsetHeight - 84)))}px`;
  w.dataset.placed = '1';
}

function raise(w) {
  w.style.zIndex = String(++z);
  wins.forEach((o) => o.classList.toggle('top', o === w));
  syncDock();
}

function syncDock() {
  const open = new Set(openOnes().map((w) => w.dataset.win));
  $$('[data-dock]', dock).forEach((d) => d.classList.toggle('running', open.has(d.dataset.dock)));
}

/** Opens (or restores and focuses) a window. `hash` picks a pane inside it (#monos in Product). */
export function openWin(id, { push = true, focus = true, hash = '', search = '' } = {}) {
  const w = wins.get(id);
  if (!w) return;
  const wasHidden = w.hidden;
  w.hidden = false;
  $(`[data-mini="${id}"]`, dock)?.remove();
  if (wasHidden && !reduced.matches) (w.style.animation = 'none', w.offsetWidth, (w.style.animation = ''));
  place(w);
  raise(w);
  if (hash) showPane(w, hash.slice(1));
  if (focus) w.focus({ preventScroll: true });
  if (push) go(w.dataset.path + search + (hash || ''), true);
  w.dispatchEvent(new CustomEvent('os:open'));
  document.body.classList.toggle('app-open', phone.matches && id !== 'home');
  if (wasHidden) $(`[data-dock="${id}"]`, dock)?.classList.add('bounce'), setTimeout(() => $(`[data-dock="${id}"]`, dock)?.classList.remove('bounce'), 1200);
}

function afterHide(push) {
  const next = topWin();
  if (next) {
    raise(next);
    next.focus({ preventScroll: true });
  }
  syncDock();
  document.body.classList.toggle('app-open', phone.matches && !!next && next.dataset.win !== 'home');
  if (push) go(next ? next.dataset.path : '/');
}

async function closeWin(id, push = true) {
  const w = wins.get(id);
  if (!w || w.hidden) return;
  await animate(w, 'closing', 150);
  w.hidden = true;
  w.classList.remove('zoomed');
  w.dispatchEvent(new CustomEvent('os:close'));
  afterHide(push);
}

async function minimize(id) {
  const w = wins.get(id);
  if (!w || phone.matches) return closeWin(id);
  await animate(w, 'minimizing', 280);
  w.hidden = true;
  const title = $('h2', w).textContent;
  const b = el('button', 'dk mini');
  b.dataset.mini = id;
  b.setAttribute('aria-label', `Restore ${title}`);
  const im = el('img');
  im.src = $('.urlbar img, .tb-title img', w).src;
  im.alt = '';
  b.append(im, el('span', 'tip', title));
  b.addEventListener('click', () => openWin(id));
  dock.insertBefore(b, $('[data-dock="trash"]', dock));
  afterHide(true);
}

function go(path, app = false) {
  if (location.pathname + location.search + location.hash !== path || !!history.state?.app !== app) history.pushState({ app }, '', path);
}

/** Opens the window of the current URL (first load and back/forward). */
function route(first = false) {
  const id = byPath.get(location.pathname) || 'home';
  // On a phone `/` is the home screen; the Workshop app opens over it only when tapped (history state `app`).
  if (id === 'home' && phone.matches && (first === true || !history.state?.app)) {
    openOnes().forEach((w) => closeWin(w.dataset.win, false));
    return;
  }
  openWin(id, { push: false, focus: booted, hash: location.hash });
}

for (const w of wins.values()) {
  const id = w.dataset.win;
  w.addEventListener('pointerdown', () => w.style.zIndex !== String(z) && raise(w), true);
  w.addEventListener('focusin', () => w.style.zIndex !== String(z) && raise(w));
  $$('[data-act]', w).forEach((b) =>
    b.addEventListener('click', (e) => {
      e.preventDefault();
      const act = b.dataset.act;
      if (act === 'close') closeWin(id);
      else if (act === 'min') minimize(id);
      else w.classList.toggle('zoomed');
    }),
  );
  $$('[data-nav]', w).forEach((b) => b.addEventListener('click', () => (b.dataset.nav === 'back' ? history.back() : history.forward())));
  $('[data-share]', w)?.addEventListener('click', async () => {
    const url = location.origin + w.dataset.path + (w.dataset.pane && w.dataset.pane !== 'overview' && w.dataset.pane !== 'quick-start' ? `#${w.dataset.pane}` : '');
    try {
      await navigator.clipboard.writeText(url);
      notify('Link copied', url.replace(/^https?:\/\//, ''));
    } catch {
      notify('Copy this link', url);
    }
  });
  w.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !e.target.closest('input,textarea,[role=menu]')) {
      e.preventDefault();
      closeWin(id);
    }
    if (e.target === w && e.key.startsWith('Arrow') && !phone.matches) {
      e.preventDefault();
      const d = 16;
      moveTo(w, w.offsetLeft + (e.key === 'ArrowLeft' ? -d : e.key === 'ArrowRight' ? d : 0), w.offsetTop + (e.key === 'ArrowUp' ? -d : e.key === 'ArrowDown' ? d : 0));
    }
  });
  drag(w);
  resize(w);
}

function moveTo(w, x, y) {
  const r = desk.getBoundingClientRect();
  w.style.left = `${Math.round(Math.max(-w.offsetWidth + 140, Math.min(x, r.width - 140)))}px`;
  w.style.top = `${Math.round(Math.max(0, Math.min(y, r.height - 60)))}px`;
}

function drag(w) {
  const bar = $('.tb', w);
  let start = null;
  bar.addEventListener('pointerdown', (e) => {
    if (phone.matches || e.button !== 0 || e.target.closest('button,a,.urlbar') || w.classList.contains('zoomed')) return;
    start = { x: e.clientX, y: e.clientY, left: w.offsetLeft, top: w.offsetTop };
    bar.setPointerCapture(e.pointerId);
  });
  bar.addEventListener('pointermove', (e) => start && moveTo(w, start.left + e.clientX - start.x, start.top + e.clientY - start.y));
  const end = () => (start = null);
  bar.addEventListener('pointerup', end);
  bar.addEventListener('pointercancel', end);
  bar.addEventListener('dblclick', (e) => !e.target.closest('button,a') && !phone.matches && w.classList.toggle('zoomed'));
}

function resize(w) {
  const grip = $('[data-resize]', w);
  let start = null;
  grip.addEventListener('pointerdown', (e) => {
    if (phone.matches || w.classList.contains('zoomed')) return;
    e.preventDefault();
    start = { x: e.clientX, y: e.clientY, w: w.offsetWidth, h: w.offsetHeight };
    grip.setPointerCapture(e.pointerId);
  });
  grip.addEventListener('pointermove', (e) => {
    if (!start) return;
    w.style.width = `${Math.max(360, start.w + e.clientX - start.x)}px`;
    w.style.height = `${Math.max(240, start.h + e.clientY - start.y)}px`;
  });
  grip.addEventListener('pointerup', () => (start = null));
}

// Clicks inside an iframe never reach the page: raise its window when it takes focus.
window.addEventListener('blur', () =>
  setTimeout(() => {
    const w = document.activeElement?.closest?.('.win');
    if (w) raise(w);
  }),
);

// Links with data-open open their window in place (a modified click still opens a new tab).
document.addEventListener('click', (e) => {
  const a = e.target.closest('[data-open]');
  if (!a || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
  e.preventDefault();
  closeMenus();
  closeSpot();
  const href = a.getAttribute('href') || '';
  const hash = a.dataset.hash || (href.includes('#') ? href.slice(href.indexOf('#')) : '');
  openWin(a.dataset.open, { hash });
});
window.addEventListener('popstate', route);

// ---- Panes: the sidebars of Product and Docs ----

function showPane(w, id) {
  const pane = $(`[data-pane="${CSS.escape(id)}"]`, w);
  if (!pane) return;
  $$('[data-pane]', w).forEach((p) => (p.hidden = p !== pane));
  $$('.sidebar [data-pane-link]', w).forEach((a) => (a.dataset.paneLink === id ? a.setAttribute('aria-current', 'page') : a.removeAttribute('aria-current')));
  w.dataset.pane = id;
  $('.wb', w).scrollTop = 0;
}
for (const w of wins.values()) {
  w.addEventListener('click', (e) => {
    const a = e.target.closest('[data-pane-link]');
    if (!a) return;
    e.preventDefault();
    showPane(w, a.dataset.paneLink);
    go(w.dataset.path + `#${a.dataset.paneLink}`);
  });
}
// TOC links scroll inside the window.
$$('.toc a').forEach((a) =>
  a.addEventListener('click', (e) => {
    e.preventDefault();
    document.getElementById(a.getAttribute('href').slice(1))?.scrollIntoView({ behavior: reduced.matches ? 'auto' : 'smooth', block: 'start' });
  }),
);
$('[data-docs-filter]')?.addEventListener('input', (e) => {
  const q = e.target.value.trim().toLowerCase();
  $$('#win-docs .sidebar [data-pane-link]').forEach((a) => {
    const text = (a.textContent + ' ' + ($(`[data-pane="${a.dataset.paneLink}"]`)?.textContent || '')).toLowerCase();
    a.hidden = !!q && !text.includes(q);
  });
});

// Tabs (the quick tour): click and arrow keys.
$$('[data-tabs]').forEach((box) => {
  const tabs = $$('[role=tab]', box);
  const pick = (t, focus) => {
    tabs.forEach((o) => {
      o.setAttribute('aria-selected', String(o === t));
      o.tabIndex = o === t ? 0 : -1;
      $('#' + o.getAttribute('aria-controls')).hidden = o !== t;
    });
    if (focus) t.focus();
  };
  tabs.forEach((t, i) => {
    t.addEventListener('click', () => pick(t));
    t.addEventListener('keydown', (e) => {
      const d = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
      if (d) pick(tabs[(i + d + tabs.length) % tabs.length], true);
    });
  });
});

// Changelog filter.
$$('[data-log]').forEach((b) =>
  b.addEventListener('click', () => {
    $$('[data-log]').forEach((o) => o.setAttribute('aria-pressed', String(o === b)));
    $$('.log ul li').forEach((li) => (li.hidden = b.dataset.log !== 'all' && li.dataset.kind !== b.dataset.log));
    $$('.log > li').forEach((r) => (r.hidden = !$$('ul li', r).some((li) => !li.hidden)));
  }),
);

// ---- Menu bar ----

let menuOpen = null;
function closeMenus(refocus) {
  if (!menuOpen) return;
  const btn = menuOpen;
  $('#' + btn.getAttribute('aria-controls')).hidden = true;
  btn.setAttribute('aria-expanded', 'false');
  menuOpen = null;
  if (refocus) btn.focus();
}
function openMenu(btn, focusFirst) {
  closeMenus();
  const m = $('#' + btn.getAttribute('aria-controls'));
  m.hidden = false;
  btn.setAttribute('aria-expanded', 'true');
  menuOpen = btn;
  if (focusFirst) $('[role=menuitem]', m)?.focus();
}
$$('[data-menu]').forEach((btn) => {
  btn.addEventListener('click', () => (menuOpen === btn ? closeMenus() : openMenu(btn, false)));
  // Like a real menu bar: once a menu is open, hovering another title switches to it.
  btn.addEventListener('pointerenter', () => menuOpen && menuOpen !== btn && openMenu(btn, false));
  btn.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown' || e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      openMenu(btn, true);
    }
  });
});
function menuKeys(box, onEscape) {
  box.addEventListener('keydown', (e) => {
    const items = $$('[role=menuitem]', box);
    const i = items.indexOf(document.activeElement);
    if (e.key === 'ArrowDown') items[(i + 1) % items.length].focus();
    else if (e.key === 'ArrowUp') items[(i - 1 + items.length) % items.length].focus();
    else if (e.key === 'Escape') onEscape();
    else if (e.key === 'Tab') onEscape(false);
    else return;
    if (e.key !== 'Tab') e.preventDefault();
  });
}
$$('.dropdown').forEach((m) => {
  menuKeys(m, (refocus = true) => closeMenus(refocus));
  m.addEventListener('click', (e) => e.target.closest('[role=menuitem]') && closeMenus());
});
document.addEventListener('pointerdown', (e) => {
  if (!e.target.closest('.mm')) closeMenus();
  if (!e.target.closest('[data-ctx]')) closeCtx();
  if (!e.target.closest('.dicon')) $$('.dicon.sel').forEach((d) => d.classList.remove('sel'));
});
$('[data-closeall]').addEventListener('click', () => {
  openOnes().forEach((w) => closeWin(w.dataset.win, false));
  go('/');
});

const clocks = $$('[data-clock]');
const tick = () => {
  const d = new Date();
  const t = d.toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' });
  clocks[0].textContent = `${d.toLocaleDateString('en-US', { weekday: 'short' })} ${d.toLocaleDateString('en-US', { month: 'short', day: 'numeric' })}  ${t}`;
  if (clocks[1]) clocks[1].textContent = t.replace(/\s?[AP]M$/, '');
};
tick();
setInterval(tick, 15_000);

// Desktop icons: a click selects (and opens, like a web desktop); arrow keys move between them.
$$('.dicon').forEach((d) => d.addEventListener('pointerdown', () => ($$('.dicon.sel').forEach((o) => o.classList.remove('sel')), d.classList.add('sel'))));
$$('.dicons').forEach((nav) =>
  nav.addEventListener('keydown', (e) => {
    const items = $$('.dicon', nav);
    const i = items.indexOf(document.activeElement);
    const d = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (d && i >= 0) (e.preventDefault(), items[(i + d + items.length) % items.length].focus());
  }),
);

// ---- Context menu on the desktop ----

const ctx = $('[data-ctx]');
function closeCtx() {
  ctx.hidden = true;
}
desk.addEventListener('contextmenu', (e) => {
  if (phone.matches || e.target.closest('.win, .dock, input, textarea')) return;
  e.preventDefault();
  ctx.hidden = false;
  const r = ctx.getBoundingClientRect();
  ctx.style.left = `${Math.min(e.clientX, innerWidth - r.width - 8)}px`;
  ctx.style.top = `${Math.min(e.clientY, innerHeight - r.height - 8)}px`;
  $('[role=menuitem]', ctx).focus();
});
menuKeys(ctx, () => closeCtx());
let wall = 0;
const nextWall = () => {
  document.body.classList.remove(`wall-${wall}`);
  wall = (wall + 1) % 3;
  if (wall) document.body.classList.add(`wall-${wall}`);
};
ctx.addEventListener('click', (e) => {
  const act = e.target.closest('[data-ctx-act]')?.dataset.ctxAct;
  if (!act) return;
  closeCtx();
  if (act === 'new-mono') openWin('adopt'), notify('New Mono', 'Real Monos are made in the app. Meanwhile, five are up for adoption.');
  else if (act === 'terminal') openWin('terminal');
  else if (act === 'wall') nextWall();
  else if (act === 'tidy') $$('.dicons').forEach((n) => n.animate?.([{ transform: 'translateY(-6px)' }, { transform: 'none' }], { duration: reduced.matches ? 1 : 300 })), monos?.say('Tidy!');
  else if (act === 'wake') monos?.wake();
  else if (act === 'about') openWin('about');
});
$('[data-wall]').addEventListener('click', nextWall);

// ---- Search (Command K) ----

const spot = $('[data-spot]');
const spotIn = $('[data-spot-input]');
const spotList = $('[data-spot-list]');
const spotAll = [...$('#spot-items').content.children];
let spotSel = 0;
let spotBack = null;
function renderSpot() {
  const q = spotIn.value.trim().toLowerCase();
  const hits = spotAll.filter((li) => !q || li.textContent.toLowerCase().includes(q)).slice(0, 12);
  spotSel = Math.min(spotSel, Math.max(0, hits.length - 1));
  spotList.replaceChildren(...hits.map((li, i) => {
    const c = li.cloneNode(true);
    c.setAttribute('aria-selected', String(i === spotSel));
    return c;
  }));
}
function openSpot() {
  spotBack = document.activeElement;
  spot.hidden = false;
  spotIn.value = '';
  spotSel = 0;
  renderSpot();
  spotIn.focus();
}
function closeSpot() {
  if (spot.hidden) return;
  spot.hidden = true;
  spotBack?.focus?.();
}
$$('[data-search-open]').forEach((b) => b.addEventListener('click', openSpot));
spotIn.addEventListener('input', () => ((spotSel = 0), renderSpot()));
spot.addEventListener('pointerdown', (e) => e.target === spot && closeSpot());
spot.addEventListener('keydown', (e) => {
  const n = spotList.children.length;
  if (e.key === 'Escape') closeSpot();
  else if (e.key === 'ArrowDown' && n) (spotSel = (spotSel + 1) % n), renderSpot();
  else if (e.key === 'ArrowUp' && n) (spotSel = (spotSel - 1 + n) % n), renderSpot();
  else if (e.key === 'Enter' && n) spotList.children[spotSel].click();
  else return;
  e.preventDefault();
});
addEventListener('keydown', (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
    e.preventDefault();
    spot.hidden ? openSpot() : closeSpot();
  }
});

// ---- Notifications ----

export function notify(title, body, { onClick, icon = 'hero-idle' } = {}) {
  const box = $('[data-toasts]');
  const x = el('button', 'x', '×');
  x.setAttribute('aria-label', 'Dismiss notification');
  const im = el('img');
  im.src = `${IMG}/${icon}.webp`;
  im.alt = '';
  const t = el('div', 'toast', im, el('div', null, el('b', null, title), el('span', null, body), el('small', null, 'zptah · now')), x);
  t.setAttribute('role', 'status');
  const done = () => t.remove();
  x.addEventListener('click', done);
  if (onClick) {
    t.style.cursor = 'pointer';
    t.addEventListener('click', (e) => e.target !== x && (onClick(), done()));
  }
  box.append(t);
  while (box.children.length > 3) box.firstChild.remove();
  setTimeout(done, 7000);
}

// ---- Terminal: a fake sandbox build that ends with a green PR ----

const LOG = [
  ['dim', '→ creating worktree ../acme-web.worktrees/fix-empty-body ... ok'],
  ['dim', '→ sandbox sbx-7f3a (node 22, pnpm 10) ready in 2.1s'],
  ['cmd', '$ pnpm install --frozen-lockfile'],
  ['', '  Packages: +812  done in 4.8s'],
  ['cmd', '$ pnpm test'],
  ['ok', '  ✓ test/api.test.ts (12)'],
  ['ok', '  ✓ test/sync.test.ts (20)'],
  ['ok', '  ✓ test/webhooks.test.ts (14)'],
  ['', '  Test Files  3 passed (3)   Tests  46 passed (46)'],
  ['cmd', '$ pnpm build'],
  ['', '  vite v7 building for production...'],
  ['ok', '  ✓ 214 modules transformed  dist/ 182 kB'],
  ['cmd', '$ gh pr create --fill'],
  ['hi', '  https://github.com/acme/web/pull/42'],
  ['dim', '→ Sunny is watching CI on #42 ...'],
  ['ok', '✓ CI green: 6 of 6 checks passed'],
];
const term = $('[data-term]');
let termRun = 0;
function runTerminal() {
  const out = $('[data-term-out]', term);
  const status = $('[data-term-status]', term);
  const run = ++termRun;
  out.replaceChildren(el('span', 'cmd', 'alex@macbook ~/code/acme-web % zptah sandbox up --branch fix/empty-body'), '\n');
  const cur = el('span', 'cur');
  out.append(cur);
  status.textContent = 'Build started';
  monos?.work(true);
  let i = 0;
  const step = () => {
    if (run !== termRun) return;
    if (i >= LOG.length) {
      cur.remove();
      out.append('\nalex@macbook ~/code/acme-web % ', el('span', 'cur'));
      status.textContent = 'Build finished. CI green.';
      monos?.work(false);
      monos?.celebrate('CI green!');
      notify('CI passed on #42', 'fix/empty-body: 6 of 6 checks passed.', { onClick: () => openWin('terminal'), icon: 'hero-celebrate' });
      return;
    }
    const [cls, text] = LOG[i++];
    cur.before(el('span', cls || null, text), '\n');
    out.scrollTop = out.scrollHeight;
    setTimeout(step, reduced.matches ? 60 : 220 + Math.random() * 360);
  };
  setTimeout(step, reduced.matches ? 60 : 600);
}
const termWin = wins.get('terminal');
termWin.addEventListener('os:open', () => {
  if (!term.dataset.ran) {
    term.dataset.ran = '1';
    runTerminal();
  }
});
termWin.addEventListener('os:close', () => {
  termRun++;
  term.dataset.ran = '';
  monos?.work(false);
});
$('[data-replay]', termWin).addEventListener('click', runTerminal);

// ---- Monos window: the live demo (/demo/, the real web app against a scripted desktop) ----

const CREW_IDS = new Set(['hero', 'tess', 'vio', 'sunny', 'blu', 'moss']);
const chatWin = wins.get('chat');
const frameBox = $('[data-chat-frame]');
let frame = null;
let ready = false;
let scene = 'mono';
let who = 'hero';
function post() {
  if (frame && ready) frame.contentWindow?.postMessage({ zptahDemo: scene, mono: who }, location.origin);
}
function pickMono(id) {
  who = CREW_IDS.has(id) ? id : 'hero';
  scene = 'mono';
  $$('.mono-row', chatWin).forEach((r) => (r.dataset.chatMono === who ? r.setAttribute('aria-current', 'true') : r.removeAttribute('aria-current')));
  $$('[data-scene]', chatWin).forEach((o) => o.setAttribute('aria-selected', String(o.dataset.scene === 'mono')));
  post();
}
chatWin.addEventListener('os:open', () => {
  pickMono(new URLSearchParams(location.search).get('mono') || who);
  if (frame || !frameBox) return;
  frame = el('iframe');
  frame.title = 'Live demo: chat with a Mono in the zptah web app (demo data)';
  frame.src = `/demo/?to=mono&mono=${who}&theme=light`;
  frame.addEventListener('load', () => setTimeout(() => $('.chat-ph', frameBox)?.remove(), 300));
  frameBox.append(frame);
});
window.addEventListener('message', (e) => {
  if (e.origin !== location.origin || !frame || e.source !== frame.contentWindow || typeof e.data !== 'object' || !e.data) return;
  if (e.data.zptahDemoReady === true) {
    ready = true;
    post();
  }
  if (e.data.zptahDemoEvent === 'approved') {
    monos?.celebrate('Approved!');
    notify('Approved', 'The webhook tests are running in the sandbox.', { icon: 'hero-celebrate' });
  } else if (e.data.zptahDemoEvent === 'sent') monos?.cheer();
});
$$('[data-scene]', chatWin).forEach((b) =>
  b.addEventListener('click', () => {
    scene = b.dataset.scene;
    $$('[data-scene]', chatWin).forEach((o) => o.setAttribute('aria-selected', String(o === b)));
    post();
  }),
);
function openChat(id) {
  const search = id && id !== 'hero' ? `?mono=${encodeURIComponent(id)}` : '';
  history.pushState({ app: true }, '', `/chat/${search}`);
  openWin('chat', { push: false });
  pickMono(id);
}
document.addEventListener('click', (e) => {
  const b = e.target.closest('[data-chat-mono]');
  if (!b) return;
  e.preventDefault();
  openChat(b.dataset.chatMono);
});

// ---- Small things: copy, download celebration, adoption, trash ----

$$('[data-copy]').forEach((b) =>
  b.addEventListener('click', async () => {
    const span = $('span', b);
    try {
      await navigator.clipboard.writeText(b.dataset.copy);
      span.textContent = 'Copied';
    } catch {
      span.textContent = 'Select it';
    }
    setTimeout(() => (span.textContent = 'Copy'), 1600);
  }),
);
$$('[data-celebrate]').forEach((a) =>
  a.addEventListener('click', () => {
    monos?.celebrate('Yay!');
    notify('Downloading zptah', 'Opening the latest release on GitHub. See you inside!', { icon: 'hero-celebrate' });
  }),
);
$$('[data-adopt]').forEach((b) =>
  b.addEventListener('click', () => {
    const card = b.closest('.pet');
    if (card.classList.contains('adopted')) return notify('Already yours', `${b.dataset.adopt} is already packing a tiny suitcase.`);
    card.classList.add('adopted');
    b.textContent = 'Adopted';
    monos?.celebrate(`Welcome, ${b.dataset.adopt}!`);
    notify('Adoption papers filed', `${b.dataset.adopt} is yours. No account was created, no data was sent.`, { icon: `crew-${card.dataset.color}` });
  }),
);
const trashMsg = $('[data-trash-msg]');
$('[data-trash-restore]').addEventListener('click', () => (trashMsg.textContent = 'Put Back failed: Monoptah (Tauri).app is busy being rewritten in Rust.'));
$('[data-trash-empty]').addEventListener('click', () => {
  const body = $('[data-trash] tbody');
  if (!body.children.length) {
    trashMsg.textContent = 'Still empty. The Monos checked twice.';
    return;
  }
  body.replaceChildren();
  $('[data-trash-count]').textContent = '0 items';
  trashMsg.textContent = 'Trash emptied. 2.5 GB set free, including one WebView.';
  monos?.celebrate('Spotless!');
});
$$('[data-trash] tbody tr').forEach((r) => r.addEventListener('click', () => ($$('[data-trash] tr.sel').forEach((o) => o.classList.remove('sel')), r.classList.add('sel'))));

// ---- Start ----

monos = initMonos({ reduced, phone, onChat: (id) => openChat(id), wins: () => openOnes() });
$('[data-wake]').addEventListener('click', () => monos.wake());

for (const w of wins.values()) if (!w.hidden) (place(w), raise(w));
route(true);
booted = true;
syncDock();
phone.addEventListener('change', () => {
  wins.forEach((w) => delete w.dataset.placed);
  openOnes().forEach(place);
  document.body.classList.toggle('app-open', phone.matches && openOnes().some((w) => w.dataset.win !== 'home'));
});
// A first visit gets a friendly hello once the page has settled.
if (!sessionStorage.getItem('zptah.hello')) {
  sessionStorage.setItem('zptah.hello', '1');
  setTimeout(() => notify('Hi, I’m the Hero Mono', 'Click any Mono on the desktop to chat. Try ⌘K to search.', { onClick: () => openChat('hero'), icon: 'hero-wave' }), 2200);
}
