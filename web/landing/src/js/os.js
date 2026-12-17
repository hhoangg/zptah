// zptah OS: the window manager, router, menu bar, terminal, notifications and live demo of the landing page.
// The page works as plain links without this script (every window path is a page of its own); with it, links open
// windows in place and the URL follows the window on top, so deep links and the back button work.
import { $, $$, el } from './dom.js';
import { initMonos } from './monos.js';

const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const phone = matchMedia('(max-width: 759px)');
const desk = $('#desk');
const wins = new Map($$('.win').map((w) => [w.dataset.win, w]));
const byPath = new Map([...wins.values()].map((w) => [w.dataset.path, w.dataset.win]));
const minis = $('[data-minis]');
let z = 20;
let placed = false;

// ---- Windows ----

const isOpen = (w) => !w.hidden && !w.classList.contains('minimized');
const openOnes = () => [...wins.values()].filter(isOpen).sort((a, b) => Number(b.style.zIndex || 0) - Number(a.style.zIndex || 0));
const topWin = () => openOnes()[0] || null;

/** On a desktop, windows get pixel positions from their CSS hints (left in % of the desk) once, clamped on screen. */
function place(w) {
  if (phone.matches || w.dataset.placed) return;
  const r = desk.getBoundingClientRect();
  const width = w.offsetWidth;
  const x = (parseFloat(getComputedStyle(w).getPropertyValue('--wx')) / 100) * r.width;
  const left = Math.max(130, Math.min(x, r.width - width - 16));
  w.style.left = `${Math.max(8, left)}px`;
  w.dataset.placed = '1';
}

function raise(w) {
  w.style.zIndex = String(++z);
  wins.forEach((o) => o.classList.toggle('top', o === w));
}

/** Opens (or restores and focuses) a window. `push` records it in history; `focus` moves keyboard focus into it. */
export function openWin(id, { push = true, focus = true } = {}) {
  const w = wins.get(id);
  if (!w) return;
  w.hidden = false;
  w.classList.remove('minimized');
  $(`[data-mini="${id}"]`, minis)?.remove();
  place(w);
  raise(w);
  if (focus) w.focus({ preventScroll: true });
  if (push) go(w.dataset.path);
  w.dispatchEvent(new CustomEvent('os:open'));
  document.body.classList.toggle('app-open', phone.matches && id !== 'workshop');
}

function afterHide(push) {
  const next = topWin();
  if (next) {
    raise(next);
    next.focus({ preventScroll: true });
  } else document.body.classList.remove('app-open');
  if (push) go(next ? next.dataset.path : '/');
  if (phone.matches) document.body.classList.toggle('app-open', !!next && next.dataset.win !== 'workshop');
}

function closeWin(id, push = true) {
  const w = wins.get(id);
  if (!w || w.hidden) return;
  w.hidden = true;
  w.classList.remove('zoomed', 'minimized');
  $(`[data-mini="${id}"]`, minis)?.remove();
  w.dispatchEvent(new CustomEvent('os:close'));
  afterHide(push);
}

function minimize(id) {
  const w = wins.get(id);
  if (!w || phone.matches) return closeWin(id);
  w.classList.add('minimized');
  w.hidden = true;
  const b = el('button', null, $('h2', w).textContent);
  b.dataset.mini = id;
  b.setAttribute('aria-label', `Restore ${$('h2', w).textContent}`);
  b.addEventListener('click', () => openWin(id));
  minis.append(b);
  afterHide(true);
}

function go(path) {
  if (location.pathname + location.search !== path) history.pushState({ win: byPath.get(path.split('?')[0]) }, '', path);
}

/** Opens the window of the current URL (first load and back/forward). */
function route() {
  const id = byPath.get(location.pathname) || (location.pathname === '/' ? 'workshop' : null);
  if (!id) return;
  if (id === 'workshop' && phone.matches) {
    openOnes().forEach((w) => w.dataset.win !== 'workshop' && closeWin(w.dataset.win, false));
    return;
  }
  openWin(id, { push: false, focus: placed });
}

for (const w of wins.values()) {
  const id = w.dataset.win;
  w.addEventListener('pointerdown', () => raise(w), true);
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
  w.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !e.target.closest('input,textarea,[role=menu]')) {
      e.preventDefault();
      closeWin(id);
    }
    // Arrow keys move a focused window (focus on the window itself or its title bar), 16px a step.
    if ((e.target === w || e.target.closest('.tb h2')) && e.key.startsWith('Arrow') && !phone.matches) {
      e.preventDefault();
      const dx = e.key === 'ArrowLeft' ? -16 : e.key === 'ArrowRight' ? 16 : 0;
      const dy = e.key === 'ArrowUp' ? -16 : e.key === 'ArrowDown' ? 16 : 0;
      moveTo(w, w.offsetLeft + dx, w.offsetTop + dy);
    }
  });
  drag(w);
}

function moveTo(w, x, y) {
  const r = desk.getBoundingClientRect();
  w.style.left = `${Math.round(Math.max(-w.offsetWidth + 120, Math.min(x, r.width - 120)))}px`;
  w.style.top = `${Math.round(Math.max(0, Math.min(y, r.height - 60)))}px`;
}

function drag(w) {
  const bar = $('.tb', w);
  let start = null;
  bar.addEventListener('pointerdown', (e) => {
    if (phone.matches || e.button !== 0 || e.target.closest('button,a') || w.classList.contains('zoomed')) return;
    start = { x: e.clientX, y: e.clientY, left: w.offsetLeft, top: w.offsetTop };
    bar.setPointerCapture(e.pointerId);
  });
  bar.addEventListener('pointermove', (e) => start && moveTo(w, start.left + e.clientX - start.x, start.top + e.clientY - start.y));
  const end = () => (start = null);
  bar.addEventListener('pointerup', end);
  bar.addEventListener('pointercancel', end);
  bar.addEventListener('dblclick', (e) => !e.target.closest('button,a') && !phone.matches && w.classList.toggle('zoomed'));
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
  closeMenu();
  openWin(a.dataset.open);
});
window.addEventListener('popstate', route);

// ---- Menu bar ----

const sysBtn = $('[data-sysmenu]');
const sysMenu = $('#sys-menu');
function closeMenu(refocus) {
  if (sysMenu.hidden) return;
  sysMenu.hidden = true;
  sysBtn.setAttribute('aria-expanded', 'false');
  if (refocus) sysBtn.focus();
}
sysBtn.addEventListener('click', () => {
  const show = sysMenu.hidden;
  sysMenu.hidden = !show;
  sysBtn.setAttribute('aria-expanded', String(show));
  if (show) $('[role=menuitem]', sysMenu).focus();
});
sysMenu.addEventListener('keydown', (e) => {
  const items = $$('[role=menuitem]', sysMenu);
  const i = items.indexOf(document.activeElement);
  if (e.key === 'ArrowDown') items[(i + 1) % items.length].focus();
  else if (e.key === 'ArrowUp') items[(i - 1 + items.length) % items.length].focus();
  else if (e.key === 'Escape') closeMenu(true);
  else return;
  e.preventDefault();
});
document.addEventListener('pointerdown', (e) => !e.target.closest('.sysmenu') && closeMenu());
sysMenu.addEventListener('focusout', (e) => !sysMenu.contains(e.relatedTarget) && e.relatedTarget !== sysBtn && closeMenu());
$('[data-closeall]').addEventListener('click', () => {
  closeMenu();
  openOnes().forEach((w) => closeWin(w.dataset.win, false));
  go('/');
});

const clock = $('[data-clock]');
const tick = () => (clock.textContent = new Date().toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' }));
tick();
setInterval(tick, 20_000);

// ---- Notifications ----

export function notify(title, body, { onClick } = {}) {
  const box = $('[data-toasts]');
  const x = el('button', 'x', 'x');
  x.setAttribute('aria-label', 'Dismiss notification');
  const t = el('div', 'toast', el('span', 'ti'), el('div', null, el('b', null, title), el('span', null, body), el('small', null, 'now')), x);
  t.setAttribute('role', 'status');
  const done = () => t.remove();
  x.addEventListener('click', done);
  if (onClick) {
    t.style.cursor = 'pointer';
    t.addEventListener('click', (e) => e.target !== x && (onClick(), done()));
  }
  box.append(t);
  setTimeout(done, 7000);
}

// ---- Terminal: a fake sandbox build that ends with a green PR ----

const LOG = [
  ['dim', '> cloning worktree fix/empty-body ... ok'],
  ['dim', '> sandbox sbx-7f3a (node 22, pnpm 10) ready in 2.1s'],
  ['cmd', '$ pnpm install --frozen-lockfile'],
  ['', '  Packages: +812 ++++++++++++++++++++ done in 4.8s'],
  ['cmd', '$ pnpm test'],
  ['ok', '  ✓ test/api.test.ts (12)'],
  ['ok', '  ✓ test/sync.test.ts (20)'],
  ['ok', '  ✓ test/webhooks.test.ts (14)'],
  ['', '  Tests  46 passed (46)'],
  ['cmd', '$ pnpm build'],
  ['', '  vite building for production...'],
  ['ok', '  ✓ 214 modules transformed  dist/ 182 kB'],
  ['cmd', '$ gh pr create --fill'],
  ['hi', '  https://github.com/acme/web/pull/42'],
  ['dim', '> Tess is watching CI on #42 ...'],
  ['ok', '✓ CI green: 6 of 6 checks passed'],
];
let monos = null;
const term = $('[data-term]');
let termRun = 0;
function runTerminal() {
  const out = $('[data-term-out]', term);
  const status = $('[data-term-status]', term);
  const run = ++termRun;
  out.replaceChildren(el('span', 'cmd', '$ zptah sandbox up acme-web --branch fix/empty-body'), '\n');
  const cur = el('span', 'cur');
  out.append(cur);
  status.textContent = 'Build started';
  monos?.work(true);
  let i = 0;
  const step = () => {
    if (run !== termRun) return;
    if (i >= LOG.length) {
      cur.remove();
      status.textContent = 'Build finished. CI green.';
      monos?.work(false);
      monos?.celebrate('CI green!');
      notify('MonoPtah', 'PR #42 CI green. 6 of 6 checks passed.', { onClick: () => openWin('terminal') });
      return;
    }
    const [cls, text] = LOG[i++];
    cur.before(el('span', cls || null, text), '\n');
    out.scrollTop = out.scrollHeight;
    setTimeout(step, reduced.matches ? 60 : 260 + Math.random() * 380);
  };
  setTimeout(step, reduced.matches ? 60 : 500);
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
$('[data-replay]', term).addEventListener('click', runTerminal);

// ---- Chat: the live demo (/demo/, the real web app against a scripted desktop) ----

const chatWin = wins.get('chat');
const frameBox = $('[data-chat-frame]');
let frame = null;
let ready = false;
let scene = 'mono';
function showScene() {
  if (frame && ready) frame.contentWindow?.postMessage({ zptahDemo: scene }, location.origin);
}
chatWin.addEventListener('os:open', () => {
  const who = new URLSearchParams(location.search).get('mono');
  $('[data-chat-who]').textContent = who && /^[A-Za-z ]{1,20}$/.test(who) ? who : 'Hero Mono';
  if (frame || !frameBox) return;
  frame = el('iframe');
  frame.title = 'Live demo: chat with a Mono in the zptah web app (demo data)';
  frame.src = `/demo/?to=${scene}&theme=light`;
  frame.addEventListener('load', () => $('.chat-ph', frameBox)?.remove());
  frameBox.append(frame);
});
window.addEventListener('message', (e) => {
  if (e.origin !== location.origin || !frame || e.source !== frame.contentWindow || typeof e.data !== 'object' || !e.data) return;
  if (e.data.zptahDemoReady === true) {
    ready = true;
    showScene();
  }
  if (e.data.zptahDemoEvent === 'approved') {
    monos?.celebrate('Approved!');
    notify('MonoPtah', 'Approved. The webhook tests are running.');
  } else if (e.data.zptahDemoEvent === 'sent') monos?.cheer();
});
$$('[data-scene]', chatWin).forEach((b) =>
  b.addEventListener('click', () => {
    scene = b.dataset.scene;
    $$('[data-scene]', chatWin).forEach((o) => o.setAttribute('aria-selected', String(o === b)));
    showScene();
  }),
);

// ---- Small things: copy, download celebration, trash ----

$$('[data-copy]').forEach((b) =>
  b.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(b.dataset.copy);
      b.textContent = 'Copied';
    } catch {
      b.textContent = 'Select it';
    }
    setTimeout(() => (b.textContent = 'Copy'), 1600);
  }),
);
$$('[data-celebrate]').forEach((a) => a.addEventListener('click', () => monos?.celebrate('Yay!')));
const trashMsg = $('[data-trash-msg]');
$('[data-trash-restore]').addEventListener('click', () => (trashMsg.textContent = 'Put Back failed: it is busy rewriting itself in Rust.'));
$('[data-trash-empty]').addEventListener('click', () => {
  const list = $('[data-trash]');
  if (!list.children.length) {
    trashMsg.textContent = 'Still empty. The Monos checked twice.';
    return;
  }
  list.replaceChildren();
  trashMsg.textContent = 'Trash emptied. 600 MB of WebView set free.';
  monos?.celebrate('Spotless!');
});

// ---- Start ----

monos = initMonos({ reduced, phone, onChat: (name) => openChat(name) });
$('[data-wake]').addEventListener('click', () => {
  closeMenu();
  monos.wake();
});
function openChat(name) {
  const search = name && name !== 'Hero Mono' ? `?mono=${encodeURIComponent(name)}` : '';
  history.pushState({ win: 'chat' }, '', `/chat/${search}`);
  openWin('chat', { push: false });
}

// Server-rendered open windows: place them, then open the window of the URL on top.
for (const w of wins.values()) if (!w.hidden) (place(w), raise(w));
if (phone.matches) wins.get('workshop').hidden = false;
route();
placed = true;
history.replaceState({ win: byPath.get(location.pathname) }, '', location.pathname + location.search);
phone.addEventListener('change', () => {
  wins.forEach((w) => delete w.dataset.placed);
  wins.get('workshop').hidden = false;
  openOnes().forEach(place);
  document.body.classList.toggle('app-open', phone.matches && openOnes().some((w) => w.dataset.win !== 'workshop'));
});
