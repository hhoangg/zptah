// The scripted demo of the zptah apps: the native desktop app (window "zptah") and the iPhone app share one small world
// of demo data. Send a message and the Mono answers; ask it to fix something and it starts a session that reads, edits,
// waits for your approval (on the desktop or the phone), runs the tests and reports. Everything is local and made up:
// no network, no account, no real names, paths or tokens.
import { $, $$, el } from './dom.js';

const SVGNS = 'http://www.w3.org/2000/svg';
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** A small path icon (the same paths as html/native.mjs). */
const PATHS = {
  check: 'M5 12l4 4 10-10', read: 'M4 5h7a3 3 0 0 1 3 3v11a2 2 0 0 0-2-2H4zM20 5h-6', search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zm9 16l-4.3-4.3',
  edit: 'M4 20h4L19 9l-4-4L4 16zM14 6l4 4', term: 'M4 5h16v14H4zM8 10l3 2-3 2M13 15h3', lock: 'M7 11V8a5 5 0 0 1 10 0v3M6 11h12v9H6z', x: 'M6 6l12 12M18 6L6 18', chev: 'M9 6l6 6-6 6',
};
function ic(name, cls = 'ni') {
  const s = document.createElementNS(SVGNS, 'svg');
  s.setAttribute('class', cls);
  s.setAttribute('viewBox', '0 0 24 24');
  s.setAttribute('aria-hidden', 'true');
  const p = document.createElementNS(SVGNS, 'path');
  p.setAttribute('d', PATHS[name]);
  s.append(p);
  return s;
}
/** Clones an avatar <svg> already in the page (sidebar rows), so the script never builds markup from strings. */
const avatarOf = (id) => $(`[data-za-mono="${id}"] svg`)?.cloneNode(true);
/** Plain text with **bold** and `code`, as nodes. */
function rich(text) {
  const out = [];
  for (const part of text.split(/(\*\*[^*]+\*\*|`[^`]+`)/)) {
    if (!part) continue;
    if (part.startsWith('**')) out.push(el('b', null, part.slice(2, -2)));
    else if (part.startsWith('`')) out.push(el('code', null, part.slice(1, -1)));
    else out.push(part);
  }
  return out;
}

const MONO_NAMES = { hero: 'Hero Mono', tess: 'Tess', vio: 'Vio', sunny: 'Sunny', blu: 'Blu', moss: 'Moss' };
const HELLO = {
  hero: "Morning! Six new issues since yesterday. Two need you: a flaky test on `main` and a webhook bug. Want me to take the webhook one?",
  tess: "Hi, I'm Tess. I triage new issues every weekday at 9:00. Today: two bugs and a question about pricing.",
  vio: "Vio here. I'm halfway through PR #212: the retry logic looks right, but one test sleeps for 5 seconds.",
  sunny: 'Sunny reporting! The build on main went red after a Node bump. I have a one-line fix ready in a sandbox.',
  blu: 'Blu here. Today: 4 tasks done, 2 waiting on you, 1 blocked by CI. Want the summary as a checklist?',
  moss: 'Moss here, with coffee. Two sessions ran overnight; both finished and their diffs are ready for review.',
};
const SUGGEST = ['Fix the webhook retry bug', 'What needs me today?', 'Review the open PRs'];

/** The task a Mono hands to a session: its title, branch, files and the command that needs approval. */
const TASK = {
  title: 'Retry failed webhooks', branch: 'fix/webhook-retries', model: 'Claude Opus 5', prov: 'claude',
  ask: 'Failed webhook deliveries are never retried. Add retries with exponential backoff and jitter, max 5 attempts. Tests green.',
  file: 'src/webhooks/retry.ts', command: 'pnpm test --filter webhooks',
  diff: [
    [' ', '12', 'export async function deliver(hook: Hook, body: string) {'],
    ['-', '13', '  return send(hook.url, body);'],
    ['+', '13', '  for (let attempt = 1; ; attempt++) {'],
    ['+', '14', '    const res = await send(hook.url, body);'],
    ['+', '15', '    if (res.ok || attempt === MAX_ATTEMPTS) return res;'],
    ['+', '16', '    await sleep(backoff(attempt) + jitter());'],
    ['+', '17', '  }'],
    [' ', '18', '}'],
  ],
};

export function initDemo({ notify, monos, openWin, hasIphone = false, isPhone, isOpen }) {
  const app = $('[data-za]');
  // A phone starts with the sidebar closed (it opens over the chat, see 20-native.css).
  if (app && isPhone()) app.classList.add('no-side');
  const ios = $('[data-ios]');
  if (!app && !ios) return null;
  const T = $('[data-za-transcript]');
  const scroller = $('[data-za-scroll]');
  const tabsBox = $('[data-za-tabs]');
  const sessBox = $('[data-za-sessions]');
  const approvalBox = $('[data-za-approval]');
  const suggestBox = $('[data-za-suggest]');
  const input = $('[data-za-input]');
  const state = { access: 'Supervised', model: 'Claude Opus 5', prov: 'claude' };

  // ---- World: conversations (Mono chats and sessions) ----
  /** id -> {id, kind: mono|session|view, title, sub, items: [], status, monoId} */
  const convs = new Map();
  const tabs = [];
  let active = null;
  const hist = [];
  const fwd = [];
  let rightMode = 'overview';
  let showRight = true;
  let pending = null; // {convId, resolve}
  let busy = false;
  let project = 'acme-web';

  // ---- More demo data: inbox, notes, workflows, the task board, habits and settings ----
  const inbox = [
    { src: 'GitHub #318', t: 'Failed webhook deliveries are never retried' },
    { src: 'Linear ENG-42', t: 'Rate-limit headers missing on 429' },
    { src: 'Jira OPS-7', t: 'Nightly backup job is slow' },
  ];
  const notes = [
    { id: 'n1', title: 'Release checklist', body: '- Bump the version\n- Green checks on main\n- Write the release notes\n- Ask Moss to watch the rollout', by: 'Blu', when: '2h ago' },
    { id: 'n2', title: 'Webhook design', body: 'Retries use exponential backoff with jitter, at most 5 attempts.\nAfter the last attempt the delivery goes to the Inbox.', by: 'you', when: 'yesterday' },
  ];
  let noteOpen = null;
  const flows = [
    { id: 'f1', title: 'New PR → review', trigger: 'Inbox trigger: a new pull request', on: true, runs: 3, steps: ['Inbox: a new pull request', 'Ask Vio: review the diff', 'Condition: changes requested?', 'Session: apply the review comments', 'Shell: pnpm test'] },
    { id: 'f2', title: 'Nightly dependency bump', trigger: 'Daily at 02:00', on: true, runs: 1, steps: ['Shell: pnpm outdated', 'For each outdated package', 'Session: bump it and fix the types', 'Shell: pnpm test', 'Ask Moss: summarize for the morning'] },
  ];
  let flowOpen = null;
  let flowRun = null; // {id, i}
  const tasks = [
    { id: 't1', title: 'Retry failed webhooks', col: 'todo', who: 'hero' },
    { id: 't2', title: 'Add rate-limit headers to 429s', col: 'todo', who: 'sunny' },
    { id: 't3', title: 'Speed up the nightly backup', col: 'doing', who: 'moss' },
    { id: 't4', title: 'Rate-limit the public API', col: 'done', who: 'vio', session: 's:ratelimit' },
    { id: 't5', title: 'Fix the flaky sync test', col: 'done', who: 'tess', session: 's:flaky' },
  ];
  const habits = {
    hero: [{ name: 'Morning briefing', when: 'Daily at 08:30', on: true, out: 'Six new issues, two need you. Four sessions finished overnight.' }],
    tess: [{ name: 'Triage new issues', when: 'Weekdays at 9:00', on: true, out: 'Two bugs labelled and assigned, one pricing question sent to the Inbox.' }],
    vio: [{ name: 'Review open PRs', when: 'Every 2 hours', on: true, out: 'PR #212 looks good; one test sleeps for 5 seconds, I left a comment.' }],
    sunny: [{ name: 'Check new PRs in a sandbox', when: 'On a new PR', on: true, out: 'Checks ran in a sandbox: lint, types and 412 tests green.' }],
    blu: [{ name: 'Summarize today', when: 'Daily at 18:00', on: true, out: 'Done today: 4 tasks. Waiting on you: 2. Blocked by CI: 1.' }],
    moss: [{ name: 'Check the playbook', when: 'Nightly', on: true, out: 'Both overnight sessions finished; their diffs are ready for review.' }],
  };
  const prefs = { page: 'general', theme: 'Light', login: true, quit: true, notify: true, sandbox: 'Worktree', phone: true, prov: { claude: true, codex: true, cursor: false, grok: false, opencode: false }, can: {} };
  let attached = null;

  /** A button that runs a demo action (handled in act()). */
  function A(cls, act, arg, ...kids) {
    const b = el('button', cls, ...kids);
    b.type = 'button';
    b.dataset.zaAct = act;
    if (arg != null) b.dataset.arg = arg;
    return b;
  }
  function sw(on, act, arg, label) {
    const b = A('za-switch', act, arg, el('i'));
    b.setAttribute('role', 'switch');
    b.setAttribute('aria-checked', String(!!on));
    b.setAttribute('aria-label', label);
    return b;
  }
  /** A small tooltip next to a control, for things a demo cannot do. */
  function hint(target, text) {
    document.querySelector('.za-hint')?.remove();
    const r = target.getBoundingClientRect();
    const h = el('div', 'za-hint', text);
    h.setAttribute('role', 'status');
    document.body.append(h);
    const w = h.offsetWidth;
    h.style.left = `${Math.round(Math.max(8, Math.min(innerWidth - w - 8, r.left + r.width / 2 - w / 2)))}px`;
    h.style.top = `${Math.round(r.top - h.offsetHeight - 8 > 4 ? r.top - h.offsetHeight - 8 : r.bottom + 8)}px`;
    setTimeout(() => h.remove(), 2800);
  }
  const listeners = new Set();
  const emit = () => listeners.forEach((f) => f());

  for (const [id, name] of Object.entries(MONO_NAMES)) convs.set(`mono:${id}`, { id: `mono:${id}`, kind: 'mono', monoId: id, title: name, sub: 'Mono', items: [{ who: 'mono', text: HELLO[id] }], status: 'idle' });
  const seed = [
    { id: 's:ratelimit', title: 'Rate-limit the public API', sub: 'feat/rate-limit', model: 'Claude Opus 5', prov: 'claude', age: '22m', diff: '+212 -18', status: 'done' },
    { id: 's:flaky', title: 'Fix the flaky sync test', sub: 'fix/flaky-sync', model: 'GPT-5.5 Codex', prov: 'codex', age: '1h', diff: '+9 -3', status: 'done' },
  ];
  for (const s of seed) convs.set(s.id, { ...s, kind: 'session', items: [{ who: 'user', text: s.title + '.' }, { who: 'text', text: 'Done. The change is on its own branch, tests pass.' }, { who: 'worked', text: 'Worked for 3m 10s' }] });

  // ---- Rendering: sidebar sessions, tabs, transcript ----
  function renderSessions() {
    if (!sessBox) return;
    sessBox.replaceChildren(
      ...[...convs.values()].filter((c) => c.kind === 'session').reverse().map((c) => {
        const b = el('button', 'za-sess');
        b.dataset.zaOpen = c.id;
        if (active === c.id) b.setAttribute('aria-current', 'true');
        const glyph = $(`.za-pop [data-prov="${c.prov}"] svg`)?.cloneNode(true);
        const mark = c.status === 'running' ? el('span', 'za-spin') : c.status === 'approval' ? el('span', 'za-wait', 'Approval') : ic('check', 'ni ok');
        b.append(
          el('span', 'za-s1', glyph, el('span', null, c.model), el('small', null, c.age || 'now')),
          el('b', 'za-s2', c.title),
          el('span', 'za-s3', el('code', null, c.sub), el('span', 'za-diff', el('i', 'add', (c.diff || '+0 -0').split(' ')[0]), ' ', el('i', 'del', (c.diff || '+0 -0').split(' ')[1])), mark),
        );
        return b;
      }),
    );
  }
  function renderTabs() {
    if (!tabsBox) return;
    tabsBox.replaceChildren(
      ...tabs.map((id) => {
        const c = convs.get(id);
        const b = el('button', 'za-tab');
        b.setAttribute('role', 'tab');
        b.setAttribute('aria-selected', String(id === active));
        b.dataset.zaOpen = id;
        const tile = el('span', 'za-tab-ic');
        const av = c.kind === 'mono' ? avatarOf(c.monoId) : c.kind === 'view' ? $(c.view === 'newmono' ? '[data-za-newmono] svg' : `[data-za-view="${c.view}"] svg`)?.cloneNode(true) : $(`.za-pop [data-prov="${c.prov}"] svg`)?.cloneNode(true);
        if (av) tile.append(av);
        const x = el('span', 'za-tab-x', ic('x', 'ni xs'));
        x.dataset.zaClose = id;
        x.setAttribute('aria-label', `Close ${c.title}`);
        b.title = `${c.title} · ${c.kind === 'mono' ? 'Mono' : c.kind === 'view' ? 'zptah' : c.sub}`;
        b.append(tile, el('span', 'za-tab-t', c.title), x);
        if (c.status === 'running' || c.status === 'approval') b.classList.add('live');
        return b;
      }),
    );
  }
  function item(it, c) {
    if (it.who === 'user') return el('div', 'za-user', ...rich(it.text));
    if (it.who === 'mono' || it.who === 'text') {
      const row = el('div', 'za-text');
      if (it.who === 'mono') row.prepend(el('span', 'za-from', avatarOf(c.monoId), MONO_NAMES[c.monoId]));
      row.append(el('p', null, ...rich(it.text)));
      return row;
    }
    if (it.who === 'thinking') return el('div', 'za-think', el('span', 'za-spin'), it.text || 'Thinking…');
    if (it.who === 'tool') {
      const r = el('div', `za-tool ${it.state || 'done'}`, ic(it.icon), el('b', null, it.verb), el('code', null, it.arg));
      if (it.meta) r.append(el('span', 'za-meta', ...it.meta.split(' ').map((m) => el('i', m.startsWith('+') ? 'add' : m.startsWith('-') ? 'del' : null, m + ' '))));
      r.append(it.state === 'running' ? el('span', 'za-spin') : it.state === 'denied' ? el('span', 'za-denied', 'Denied') : ic('check', 'ni ok'));
      return r;
    }
    if (it.who === 'diff') {
      const head = A('za-dh', 'diff-toggle', null, el('code', null, TASK.file), el('span', 'za-meta', el('i', 'add', '+5 '), el('i', 'del', '-1')), ic('chev', `ni xs za-dchev${it.closed ? '' : ' open'}`));
      head.setAttribute('aria-expanded', String(!it.closed));
      const card = el('div', 'za-diffcard', head);
      if (!it.closed) for (const [k, n, t] of TASK.diff) card.append(el('div', `za-dl ${k === '+' ? 'add' : k === '-' ? 'del' : ''}`, el('span', 'ln', n), el('span', 'gut', k), el('span', 'tx', t)));
      return card;
    }
    if (it.who === 'card') {
      const s = convs.get(it.session);
      const b = el('button', 'za-card');
      b.dataset.zaOpen = it.session;
      b.append(el('span', 'za-s1', $(`.za-pop [data-prov="${s.prov}"] svg`)?.cloneNode(true), el('span', null, s.model)), el('b', null, s.title), el('span', 'za-s3', el('code', null, s.sub), el('small', null, 'Open session ›')));
      return b;
    }
    if (it.who === 'worked') return el('div', 'za-worked', ic('check', 'ni ok'), it.text);
    if (it.who === 'files') {
      const t = A('za-files-t', 'files-toggle', null, ic('chev', `ni xs za-dchev${it.open ? ' open' : ''}`), '2 Files');
      t.setAttribute('aria-expanded', String(!!it.open));
      const btns = it.state
        ? [el('span', 'za-files-s', it.state === 'kept' ? 'Kept' : 'Undone')]
        : [A('', 'files-undo', null, 'Undo All'), A('', 'files-keep', null, 'Keep All'), A('pri', 'files-review', null, 'Review')];
      const box = el('div', 'za-files', el('div', 'za-files-r', t, el('span', 'za-files-b', ...btns)));
      if (it.open)
        box.append(
          ...[[TASK.file, '+4', '-1'], ['src/webhooks/config.ts', '+1', '-0']].map(([f, a, d]) => {
            const r = A('za-file', 'files-review', null, el('code', null, f), el('span', 'za-meta', el('i', 'add', a + ' '), el('i', 'del', d)));
            return r;
          }),
        );
      return box;
    }
    return el('div');
  }
  function renderTranscript() {
    if (!T) return;
    const c = convs.get(active);
    if (!c) return;
    if (c.kind === 'view') T.replaceChildren(VIEWS[c.view]());
    else T.replaceChildren(...(c.kind === 'mono' ? [monoIntro(c)] : []), ...c.items.map((it) => item(it, c)));
    $('[data-za-branch]').textContent = c.kind === 'session' ? c.sub : 'main';
    $('[data-za-under]').hidden = c.kind !== 'session';
    input.placeholder = c.kind === 'mono' ? `Message ${c.title}` : 'Ask, build, or describe a change\u2026';
    renderRight(c);
    suggestBox.hidden = c.kind !== 'mono' || busy;
    renderApproval();
    // Chats stick to the newest message; views start at the top.
    if (c.kind === 'view') {
      if (lastView !== active) scroller.scrollTop = 0;
      lastView = active;
    } else ((lastView = null), requestAnimationFrame(() => (scroller.scrollTop = scroller.scrollHeight)));
  }
  let lastView = null;
  /** The empty-state header of a Mono chat, as in the app: avatar, name pill, what it can see. */
  function monoIntro(c) {
    return el('div', 'za-intro', avatarOf(c.monoId), el('span', 'za-pill', c.title), el('p', null, `I can see every session, note and folder in ${project}. Ask what\u2019s going on, or hand me work.`));
  }
  /** The right panel of a Mono: status, Today numbers, Up next (the app's Mono overview). */
  function renderRight(c) {
    const r = $('[data-za-right]');
    if (!r) return;
    $$('[data-za-rp]').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.zaRp === rightMode)));
    r.hidden = !showRight || (rightMode === 'overview' && c.kind !== 'mono');
    if (r.hidden) return;
    const all = [...convs.values()].filter((s) => s.kind === 'session');
    if (rightMode === 'changes') {
      const rows = all.filter((s) => s.diff && s.diff !== '+0 -0');
      return r.replaceChildren(
        el('p', 'za-r-h', 'Changes'),
        ...(rows.length
          ? rows.map((s) => {
              const [a, d] = s.diff.split(' ');
              const b = el('button', 'za-r-row', el('span', null, el('b', null, s.title), el('small', null, s.branch || s.sub || '')), el('span', 'za-diff', el('i', 'add', a), ' ', el('i', 'del', d)));
              b.dataset.zaOpen = s.id;
              return b;
            })
          : [el('p', 'za-r-t', 'No changes yet. Ask a Mono to fix something.')]),
      );
    }
    if (rightMode === 'history') {
      return r.replaceChildren(
        el('p', 'za-r-h', 'Recently opened'),
        ...[...hist, active].filter((id, i, a) => id && a.lastIndexOf(id) === i).reverse().slice(0, 8).map((id) => {
          const h = convs.get(id);
          const b = el('button', 'za-r-row', el('span', null, el('b', null, h.title), el('small', null, h.kind === 'mono' ? 'Mono' : h.kind === 'view' ? 'View' : 'Session')));
          b.dataset.zaOpen = id;
          b.toggleAttribute('aria-current', id === active);
          return b;
        }),
      );
    }
    if (c.kind !== 'mono') return;
    const sessions = [...convs.values()].filter((s) => s.kind === 'session' && (s.monoId === c.monoId || c.monoId === 'hero'));
    const live = sessions.some((s) => s.status !== 'done');
    const stat = (n, l, act, cls) => A('za-stat', act, c.monoId, el('b', cls, n), el('small', null, l));
    const hs = habits[c.monoId] || [];
    r.replaceChildren(
      el('div', 'za-r-head', avatarOf(c.monoId), el('span', null, el('b', null, c.title), el('small', null, live ? 'Working' : 'Idle'))),
      el('p', 'za-r-h', 'Today'),
      el('div', 'za-stats', stat('2', 'PRs merged', 'prs'), stat('+217 -40', 'Lines changed', 'changes', 'add'), stat(String(sessions.length), 'Sessions', 'history'), stat(`${hs.filter((h) => h.ran).length}/${hs.length}`, 'Habits run', 'habit-run')),
      el('p', 'za-r-h', 'Habits'),
      ...(hs.length
        ? hs.map((h, i) => el('div', 'za-habit', el('span', null, el('b', null, h.name), el('small', null, h.on ? h.when : 'Paused')), A('za-mini', 'habit-run', `${c.monoId}:${i}`, 'Run now'), sw(h.on, 'habit-toggle', `${c.monoId}:${i}`, `${h.name} on`)))
        : [el('p', 'za-r-t', 'No habits yet. Ask this Mono to put recurring work on a habit.')]),
      el('p', 'za-r-h', 'New today'),
      el('p', 'za-r-t', (HELLO[c.monoId] || '').split('. ')[0] + '.'),
    );
  }
  function render() {
    const pill = $('.za-diffpill');
    if (pill) {
      const sum = [...convs.values()].filter((c) => c.kind === 'session').map((c) => (c.diff || '+0 -0').split(' ').map((n) => Math.abs(parseInt(n, 10))));
      pill.firstElementChild.textContent = '+' + sum.reduce((a, [x]) => a + x, 0);
      pill.lastElementChild.textContent = '-' + sum.reduce((a, [, y]) => a + y, 0);
    }
    renderSessions();
    renderTabs();
    renderTranscript();
    const count = { inbox: inbox.filter((i) => !i.session).length, tasks: tasks.filter((t) => t.col !== 'done').length, notes: notes.length };
    $$('[data-za-count]').forEach((n) => (n.textContent = count[n.dataset.zaCount] || ''));
    $$('[data-za-mono]').forEach((b) => ($('[data-za-mono-live]', b).hidden = ![...convs.values()].some((s) => s.kind === 'session' && s.monoId === b.dataset.zaMono && s.status !== 'done')));
    $$('[data-za-mono]').forEach((b) => (`mono:${b.dataset.zaMono}` === active ? b.setAttribute('aria-current', 'true') : b.removeAttribute('aria-current')));
    $$('[data-za-view]').forEach((b) => (`view:${b.dataset.zaView}` === active ? b.setAttribute('aria-current', 'true') : b.removeAttribute('aria-current')));
    emit();
  }
  function open(id, nav = false) {
    if (!convs.has(id)) return;
    if (!nav && active && active !== id) (hist.push(active), (fwd.length = 0));
    if (!tabs.includes(id)) tabs.push(id);
    if (tabs.length > 4) tabs.splice(tabs.findIndex((t) => t !== id && convs.get(t)?.status !== 'running'), 1);
    active = id;
    render();
    const back = $('[data-za-back]');
    if (back) back.disabled = !hist.some((h) => convs.has(h));
    const fw = $('[data-za-fwd]');
    if (fw) fw.disabled = !fwd.length;
  }
  function go(dir) {
    const from = dir < 0 ? hist : fwd;
    const to = dir < 0 ? fwd : hist;
    let id;
    while (from.length && !convs.has((id = from.pop())));
    if (!id || !convs.has(id)) return;
    to.push(active);
    open(id, true);
  }
  function close(id) {
    const i = tabs.indexOf(id);
    if (i < 0 || tabs.length === 1) return;
    tabs.splice(i, 1);
    if (active === id) active = tabs[Math.max(0, i - 1)];
    render();
  }

  // ---- App views of the sidebar (Today, Inbox, Notes, Workflows) ----
  const VIEWS = {
    today() {
      const done = [...convs.values()].filter((c) => c.kind === 'session' && c.status === 'done').length;
      const waiting = inbox.filter((i) => !i.session).length;
      const rows = [
        A('za-li', 'goto', 'view:inbox', el('b', null, `${waiting} waiting on you`), el('span', null, 'New items in the Inbox'), ic('chev', 'ni xs')),
        A('za-li', 'changes', null, el('b', null, `${done} session${done === 1 ? '' : 's'} finished`), el('span', null, 'Diffs ready for review'), ic('chev', 'ni xs')),
        A('za-li', 'goto', 'view:tasks', el('b', null, `${tasks.filter((t) => t.col === 'doing').length} in progress`), el('span', null, 'On the task board'), ic('chev', 'ni xs')),
      ];
      const hab = Object.entries(habits).flatMap(([id, hs]) => hs.map((h) => A('za-li', 'goto', `mono:${id}`, avatarOf(id), el('b', null, h.name), el('span', null, `${MONO_NAMES[id]} · ${h.on ? h.when : 'Paused'}${h.ran ? ' · ran today' : ''}`), ic('chev', 'ni xs'))));
      return el('div', 'za-viewpane', el('h3', null, 'Today'), el('p', 'za-muted', 'What your Monos did and what waits for you.'), el('div', 'za-list2', ...rows), el('p', 'za-r-h', 'Habits'), el('div', 'za-list2', ...hab));
    },
    inbox() {
      const box = el('div', 'za-viewpane', el('h3', null, 'Inbox'), el('p', 'za-muted', 'GitHub, GitLab, Linear, Jira, ClickUp and Azure DevOps. Demo items.'));
      const ul = el('ul', 'za-list');
      for (const it of inbox) {
        const b = it.session ? el('button', 'za-mini', 'Open session') : el('button', 'za-mini pri', 'Start work');
        b.type = 'button';
        if (it.session) b.dataset.zaOpen = it.session;
        else b.dataset.zaStart = it.t;
        ul.append(el('li', null, el('b', null, it.t), el('span', null, it.session ? `${it.src} · in progress` : it.src), b));
      }
      box.append(ul);
      return box;
    },
    notes() {
      const n = notes.find((x) => x.id === noteOpen);
      if (n) {
        const title = el('input', 'za-note-title');
        title.value = n.title;
        title.dataset.zaNote = 'title';
        title.setAttribute('aria-label', 'Note title');
        const body = el('textarea', 'za-note-body');
        body.value = n.body;
        body.dataset.zaNote = 'body';
        body.rows = 10;
        body.setAttribute('aria-label', 'Note');
        return el('div', 'za-viewpane', A('za-backlink', 'note-back', null, ic('chev', 'ni xs flip'), 'All notes'), title, el('p', 'za-muted', `Edited by ${n.by}, ${n.when}`), body,
          el('div', 'za-row', A('za-mini pri', 'note-ask', n.id, 'Ask Hero Mono about this note'), A('za-mini', 'note-del', n.id, 'Delete')));
      }
      return el('div', 'za-viewpane', el('div', 'za-vhead', el('h3', null, 'Notes'), A('za-mini pri', 'note-new', null, 'New note')), el('p', 'za-muted', 'Notes your Monos can read and write. Demo notes, edits stay in this page.'),
        el('div', 'za-list2', ...notes.map((x) => A('za-li', 'note-open', x.id, el('b', null, x.title || 'Untitled'), el('span', null, `Edited by ${x.by}, ${x.when}`), ic('chev', 'ni xs')))));
    },
    workflows() {
      const f = flows.find((x) => x.id === flowOpen);
      if (f) {
        const running = flowRun?.id === f.id;
        const steps = f.steps.map((t, i) => {
          const st = running ? (i < flowRun.i ? 'done' : i === flowRun.i ? 'running' : 'wait') : 'idle';
          return el('li', `za-step ${st}`, st === 'done' ? ic('check', 'ni ok') : st === 'running' ? el('span', 'za-spin') : el('span', 'za-dot'), el('span', null, t));
        });
        const run = A('za-mini pri', 'flow-run', f.id, running ? 'Running…' : 'Run now');
        run.disabled = running || !f.on;
        return el('div', 'za-viewpane', A('za-backlink', 'flow-back', null, ic('chev', 'ni xs flip'), 'All workflows'),
          el('div', 'za-vhead', el('h3', null, f.title), el('span', 'za-row', sw(f.on, 'flow-toggle', f.id, 'Workflow on'), run)),
          el('p', 'za-muted', `${f.trigger} · ran ${f.runs} time${f.runs === 1 ? '' : 's'} today${f.on ? '' : ' · paused'}`), el('ol', 'za-steps', ...steps));
      }
      return el('div', 'za-viewpane', el('h3', null, 'Workflows'), el('p', 'za-muted', 'Graphs of session, shell, ask-a-Mono, condition, for-each and loop steps.'),
        el('div', 'za-list2', ...flows.map((x) => A('za-li', 'flow-open', x.id, el('b', null, x.title), el('span', null, `${x.trigger} · ${x.on ? `ran ${x.runs}× today` : 'paused'}`), ic('chev', 'ni xs')))));
    },
    tasks() {
      const col = (id, name) =>
        el('div', 'za-col2', el('p', 'za-r-h', `${name} · ${tasks.filter((t) => t.col === id).length}`),
          ...tasks.filter((t) => t.col === id).map((t) => {
            const btns = id === 'todo' ? [A('za-mini pri', 'task-start', t.id, 'Start')] : id === 'doing' ? [t.session ? Object.assign(el('button', 'za-mini', 'Open'), { type: 'button' }) : null, A('za-mini', 'task-done', t.id, 'Done')].filter(Boolean) : [A('za-mini', 'task-reopen', t.id, 'Reopen')];
            if (id === 'doing' && t.session) btns[0].dataset.zaOpen = t.session;
            return el('div', 'za-task', el('b', null, t.title), el('span', 'za-task-m', avatarOf(t.who) || '', MONO_NAMES[t.who]), el('span', 'za-row', ...btns));
          }));
      const add = el('input', 'za-task-in');
      add.placeholder = 'Add a task and press Enter';
      add.dataset.zaTaskNew = '';
      add.setAttribute('aria-label', 'New task');
      return el('div', 'za-viewpane wide', el('div', 'za-vhead', el('h3', null, 'Tasks'), el('span', 'za-muted', 'Blu keeps this board. Start a task and a Mono runs it.')), el('div', 'za-row', add, A('za-mini pri', 'task-add', null, 'Add')), el('div', 'za-board', col('todo', 'To do'), col('doing', 'In progress'), col('done', 'Done')));
    },
    settings() {
      const pages = [['general', 'General'], ['providers', 'Providers'], ['monos', 'Monos'], ['sandboxes', 'Sandboxes'], ['remote', 'Phone & remote']];
      const nav = el('nav', 'za-snav', ...pages.map(([id, n]) => {
        const b = A('', 'set-page', id, n);
        if (prefs.page === id) b.setAttribute('aria-current', 'true');
        return b;
      }));
      const row = (label, sub, ctl) => el('div', 'za-srow', el('span', null, el('b', null, label), sub ? el('small', null, sub) : ''), ctl);
      const radio = (key, vals) => el('span', 'za-radio', ...vals.map((v) => {
        const b = A('', 'set-radio', `${key}:${v}`, v);
        b.setAttribute('aria-pressed', String(prefs[key] === v));
        return b;
      }));
      let body;
      if (prefs.page === 'general')
        body = [row('Theme', 'The demo shows the light theme', radio('theme', ['Light', 'Dark', 'System'])), row('Open at login', null, sw(prefs.login, 'set-toggle', 'login', 'Open at login')), row('Confirm before quitting', 'While a session is running', sw(prefs.quit, 'set-toggle', 'quit', 'Confirm before quitting')), row('Notifications', 'When a turn finishes or needs you', sw(prefs.notify, 'set-toggle', 'notify', 'Notifications'))];
      else if (prefs.page === 'providers')
        body = [['claude', 'Claude Code'], ['codex', 'Codex'], ['cursor', 'Cursor'], ['grok', 'Grok Build'], ['opencode', 'OpenCode']].map(([id, n]) => row(n, prefs.prov[id] === 'busy' ? 'Signing in…' : prefs.prov[id] ? 'Signed in · demo account' : 'Not signed in', A(prefs.prov[id] === true ? 'za-mini' : 'za-mini pri', 'prov', id, prefs.prov[id] === true ? 'Sign out' : 'Sign in')));
      else if (prefs.page === 'monos')
        body = Object.keys(MONO_NAMES).map((id) => row(MONO_NAMES[id], `${(habits[id] || []).length} habit · can start sessions`, el('span', 'za-row', sw(prefs.can[id] !== false, 'set-can', id, `${MONO_NAMES[id]} can start sessions`), A('za-mini', 'goto', `mono:${id}`, 'Open'))));
      else if (prefs.page === 'sandboxes')
        body = [row('Where sessions run', 'Each session gets its own copy of the project', radio('sandbox', ['Worktree', 'Docker', 'Cloud'])), row('Clean up merged worktrees', null, sw(prefs.clean !== false, 'set-toggle', 'clean', 'Clean up merged worktrees'))];
      else body = [hasIphone ? row('iPhone (demo)', 'Paired · approvals and chat on the go', A('za-mini pri', 'open-iphone', null, 'Open iPhone app')) : row('Phone (web companion)', 'Approvals and Mono chats at zptah.app', A('za-mini', 'hint', 'Open zptah.app on your phone and pair it in the real app.', 'Pair')), row('Allow approvals from the phone', null, sw(prefs.phone, 'set-toggle', 'phone', 'Allow approvals from the phone')), row('Remote Host', 'Run sessions on another machine', A('za-mini', 'hint', 'Pair a Host with zptah-host in the real app.', 'Add Host'))];
      return el('div', 'za-viewpane wide', el('h3', null, 'Settings'), el('div', 'za-settings', nav, el('div', 'za-spage', ...body)));
    },
    newmono() {
      const name = el('input', 'za-note-title');
      name.dataset.zaNm = 'name';
      name.placeholder = 'Name your Mono';
      name.setAttribute('aria-label', 'Mono name');
      name.value = draft.name;
      const pick = el('div', 'za-sprites', ...Object.keys(MONO_NAMES).filter((id) => BASE.includes(id)).map((id) => {
        const b = A('za-sprite', 'nm-sprite', id, avatarOf(id));
        b.setAttribute('aria-pressed', String(draft.sprite === id));
        b.setAttribute('aria-label', `Look like ${MONO_NAMES[id]}`);
        return b;
      }));
      const job = el('input', 'za-task-in');
      job.dataset.zaNm = 'job';
      job.placeholder = 'What should it look after? e.g. "Keep the docs up to date"';
      job.setAttribute('aria-label', 'What the Mono looks after');
      job.value = draft.job;
      return el('div', 'za-viewpane', el('h3', null, 'New mono'), el('p', 'za-muted', 'A Mono is a helper with a memory. It can start sessions, watch them and ask you.'), name, el('p', 'za-r-h', 'Look'), pick, el('p', 'za-r-h', 'Job'), job, el('div', 'za-row', A('za-mini pri', 'nm-create', null, 'Create Mono'), A('za-mini', 'goto', 'mono:hero', 'Cancel')));
    },
  };
  const BASE = Object.keys(MONO_NAMES);
  const draft = { name: '', job: '', sprite: 'tess' };
  const VIEW_TITLES = { newmono: 'New mono' };
  for (const v of Object.keys(VIEWS)) convs.set(`view:${v}`, { id: `view:${v}`, kind: 'view', view: v, title: VIEW_TITLES[v] || v[0].toUpperCase() + v.slice(1), items: [] });

  // ---- Scripts ----
  async function push(c, it, delay = 0) {
    if (delay) await wait(delay);
    c.items.push(it);
    if (c.id === active) renderTranscript();
    emit();
    return it;
  }
  async function stream(c, who, text) {
    const it = { who, text: '' };
    c.items.push(it);
    for (const w of text.split(' ')) {
      it.text += (it.text ? ' ' : '') + w;
      if (c.id === active) {
        const last = T.lastElementChild;
        last?.replaceWith(item(it, c));
        if (!last) renderTranscript();
        scroller.scrollTop = scroller.scrollHeight;
      }
      await wait(28 + Math.random() * 40);
    }
    emit();
  }
  function setThinking(c, on, text) {
    c.items = c.items.filter((i) => i.who !== 'thinking');
    if (on) c.items.push({ who: 'thinking', text });
    if (c.id === active) renderTranscript();
  }

  async function monoReply(c, text) {
    busy = true;
    const low = text.toLowerCase();
    setThinking(c, true);
    await wait(900);
    setThinking(c, false);
    const note = text.match(/^Summarize the note “(.*)”$/);
    if (note) {
      const n = notes.find((x) => (x.title || 'Untitled') === note[1]);
      const lines = (n?.body || '').split('\n').map((l) => l.replace(/^- /, '').trim()).filter(Boolean);
      await stream(c, 'mono', lines.length ? `“${note[1]}” in short: ${lines.slice(0, 3).join('; ')}.${lines.length > 3 ? ` Plus ${lines.length - 3} more.` : ''} Want me to turn it into tasks?` : `“${note[1]}” is empty so far. Write a few lines and I'll keep them in mind.`);
      busy = false;
      return render();
    }
    if (/\(attached .+\)$/.test(text)) {
      await stream(c, 'mono', 'Thanks for the screenshot. I can see a 500 from the webhook endpoint in it. Want me to start a session to fix it?');
      busy = false;
      return render();
    }
    if (/fix|bug|webhook|retry|test|build/.test(low)) {
      await stream(c, 'mono', "On it. I started a session with a goal: **retries with backoff, tests green**. I'll ask you before anything risky.");
      const s = startSession(c.monoId);
      await push(c, { who: 'card', session: s.id }, 300);
      busy = false;
      render();
      return;
    }
    if (/today|need|waiting/.test(low)) await stream(c, 'mono', 'Two things need you: the webhook bug (GitHub #318) and a flaky test on `main`. Four sessions finished overnight; their diffs are in Review.');
    else if (/review|pr/.test(low)) await stream(c, 'mono', "Vio is on PR #212. One test sleeps for 5 seconds; I'd swap it for a fake timer. Want me to ask Vio to push that?");
    else await stream(c, 'mono', "Got it. In the real app I'd plan this, start a session in its own worktree and keep you posted. Try: “Fix the webhook retry bug”.");
    busy = false;
    render();
  }

  function startSession(monoId, title = TASK.title) {
    const id = `s:${Date.now()}`;
    const s = { id, kind: 'session', title, sub: TASK.branch, model: state.model, prov: state.prov, age: 'now', diff: '+0 -0', status: 'running', monoId, items: [{ who: 'user', text: TASK.ask }] };
    convs.set(id, s);
    if (!tabs.includes(id)) tabs.push(id);
    renderSessions();
    renderTabs();
    runSession(s);
    return s;
  }

  async function runSession(s) {
    setThinking(s, true);
    await wait(1100);
    setThinking(s, false);
    await stream(s, 'text', "I'll look at how deliveries are sent first.");
    const steps = [
      { who: 'tool', icon: 'read', verb: 'Read', arg: TASK.file },
      { who: 'tool', icon: 'search', verb: 'Search', arg: 'send\\(hook' , meta: '4 results' },
      { who: 'tool', icon: 'read', verb: 'Read', arg: 'test/webhooks.test.ts' },
    ];
    for (const st of steps) {
      const it = await push(s, { ...st, state: 'running' }, 500);
      await wait(700);
      it.state = 'done';
      if (s.id === active) renderTranscript();
    }
    await stream(s, 'text', 'Deliveries are sent once and dropped on failure. Adding a retry loop with exponential backoff and jitter.');
    const ed = await push(s, { who: 'tool', icon: 'edit', verb: 'Edit', arg: TASK.file, meta: '+5 -1', state: 'running' }, 400);
    await wait(800);
    ed.state = 'done';
    s.diff = '+5 -1';
    await push(s, { who: 'diff' });
    renderSessions();
    // The command needs approval unless the access mode reviews approvals automatically.
    const bash = await push(s, { who: 'tool', icon: 'term', verb: 'Run', arg: TASK.command, state: 'running' }, 500);
    let allowed = true;
    if (state.access === 'Read-only') {
      bash.state = 'denied';
      await stream(s, 'text', 'Read-only access: I did not run the tests. Switch access to Supervised to let me ask you.');
      return finish(s, false);
    }
    if (state.access === 'Supervised' || state.access === 'Auto-accept edits') {
      s.status = 'approval';
      setThinking(s, true, 'Waiting for approval');
      render();
      if (!isPhone()) notify?.('Waiting for approval', `${s.title}: run ${TASK.command}. Approve here or on your phone.`, { icon: 'hero-thinking', onClick: () => openWin(hasIphone ? 'iphone' : 'chat') });
      allowed = await new Promise((resolve) => ((pending = { convId: s.id, resolve }), render()));
      pending = null;
      setThinking(s, false);
    } else await push(s, { who: 'thinking', text: 'Approved automatically (' + state.access + ')' }, 300), await wait(700), setThinking(s, false);
    s.status = 'running';
    render();
    if (!allowed) {
      bash.state = 'denied';
      await stream(s, 'text', "Okay, I won't run it. The change is ready for you to test by hand.");
      return finish(s, false);
    }
    await wait(1600);
    bash.state = 'done';
    bash.meta = '46 passed';
    if (s.id === active) renderTranscript();
    await stream(s, 'text', 'Retries now back off exponentially with jitter, at most 5 attempts. All 46 webhook tests pass.');
    finish(s, true);
  }
  async function finish(s, ok) {
    s.status = 'done';
    for (const t of tasks) if (t.session === s.id) t.col = 'done';
    await push(s, { who: 'worked', text: 'Worked for 1m 12s' }, 200);
    await push(s, { who: 'files' });
    render();
    if (s.monoId) {
      const m = convs.get(`mono:${s.monoId}`);
      m.items.push({ who: 'mono', text: ok ? `**${s.title}** is done: tests green, diff ready for review.` : `**${s.title}** stopped before the tests. The diff is ready if you want it.` });

    }
    if (ok) {
      monos?.celebrate('Tests green!');
      notify?.('Session finished', `${s.title}: 46 tests passed.`, { icon: 'hero-celebrate', onClick: () => (openWin('chat'), open(s.id)) });
    }
    emit();
  }

  function answer(allow) {
    if (!pending) return;
    const r = pending.resolve;
    approvalBox.hidden = true;
    if (allow) monos?.celebrate('Approved!');
    r(allow);
    render();
  }
  function renderApproval() {
    const show = pending && pending.convId === active;
    approvalBox.hidden = !show;
    if (!show) return;
    const head = el('div', 'za-ap-h', ic('lock', 'ni lock'), el('span', null, 'Run a shell command'), el('span', 'za-ap-b'));
    const deny = el('button', 'za-ap-btn', 'Deny');
    const sess = el('button', 'za-ap-btn soft', 'Allow for this session');
    const once = el('button', 'za-ap-btn solid', 'Allow once');
    deny.addEventListener('click', () => answer(false));
    sess.addEventListener('click', () => answer(true));
    once.addEventListener('click', () => answer(true));
    head.lastChild.append(deny, sess, once);
    approvalBox.replaceChildren(head, el('pre', 'za-ap-d', `$ ${TASK.command}\n  in ~/code/acme-web (worktree ${TASK.branch})`));
    if (!isPhone()) setTimeout(() => once.focus({ preventScroll: true }), 50);
  }

  // ---- Desktop app: events ----
  if (app) {
    suggestBox.replaceChildren(...SUGGEST.map((t) => {
      const b = el('button', 'za-sug', t);
      b.type = 'button';
      b.addEventListener('click', () => send(t));
      return b;
    }));
    const root = app.closest('.win') || app;
    const closeMenus = () =>
      $$('[data-za-menu-pop]', app).forEach((m) => {
        m.hidden = true;
        $(`[data-za-menu="${m.dataset.zaMenuPop}"]`, app)?.setAttribute('aria-expanded', 'false');
      });
    function toggleMenu(btn) {
      const pop = $(`[data-za-menu-pop="${btn.dataset.zaMenu}"]`, app);
      const show = pop.hidden;
      closeMenus();
      if (!show) return;
      pop.hidden = false;
      btn.setAttribute('aria-expanded', 'true');
      $('[role=menuitem]', pop)?.focus();
    }
    app.addEventListener('keydown', (e) => {
      const pop = e.target.closest?.('[data-za-menu-pop]');
      if (!pop) return;
      const list = $$('[role=menuitem]', pop);
      const i = list.indexOf(document.activeElement);
      if (e.key === 'ArrowDown') list[(i + 1) % list.length].focus();
      else if (e.key === 'ArrowUp') list[(i - 1 + list.length) % list.length].focus();
      else if (e.key === 'Escape') (closeMenus(), $(`[data-za-menu="${pop.dataset.zaMenuPop}"]`, app)?.focus());
      else return;
      e.preventDefault();
      e.stopPropagation();
    });
    document.addEventListener('pointerdown', (e) => !e.target.closest('[data-za-menu], [data-za-menu-pop]') && closeMenus());
    function runCmd(c) {
      if (c.startsWith('proj:')) {
        const name = c.slice(5);
        $('[data-za-projname]', app).textContent = name;
        project = name;
        render();
        $$('[data-za-cmd^="proj:"] .za-ck', app).forEach((k) => (k.textContent = k.parentElement.dataset.zaCmd === c ? '✓' : ''));
        return name === 'acme-web' ? null : notify?.(`Switched to ${name}`, 'Demo data: every project shows the same Monos and sessions here.');
      }
      if (c === 'new') return (open('mono:hero'), input.focus());
      if (c === 'note') return act('note-new');
      if (c.startsWith('act:')) return runAction(c.slice(4));
      if (c === 'refresh') return (render(), notify?.('Sessions refreshed', 'Everything is up to date.'));
      if (c === 'addproj') return hint($('[data-za-menu="proj"]', app), 'In the app you pick a folder or clone a repository. The demo has three projects.');
      if (c === 'settings') return ((prefs.page = 'sandboxes'), open('view:settings'));
    }
    // ---- Every demo control: one handler for data-za-act ----
    function sessionFor() {
      const c = convs.get(active);
      if (c?.kind === 'session') return c;
      return [...convs.values()].filter((x) => x.kind === 'session').pop();
    }
    async function runHabit(id, i) {
      const h = habits[id]?.[i];
      if (!h) return;
      const c = convs.get(`mono:${id}`);
      open(c.id);
      if (busy) return hint($('[data-za-input]'), 'One moment, a Mono is still answering.');
      busy = true;
      c.items.push({ who: 'user', text: `Run “${h.name}” now.` });
      setThinking(c, true, `Running ${h.name}`);
      await wait(1100);
      setThinking(c, false);
      await stream(c, 'mono', h.out);
      h.ran = true;
      busy = false;
      render();
    }
    function act(name, arg, btn) {
      const it = (who) => convs.get(active)?.items.find((x) => x.who === who);
      switch (name) {
        case 'goto': return open(arg);
        case 'hint': return hint(btn, arg);
        case 'changes': return ((rightMode = 'changes'), (showRight = true), render());
        case 'history': return ((rightMode = 'history'), (showRight = true), render());
        case 'prs': return hint(btn, 'Merged today: #212 retry logic and #305 rate limits (demo).');
        case 'habit-run': {
          const [id, i] = arg.includes(':') ? arg.split(':') : [arg, 0];
          return runHabit(id, Number(i));
        }
        case 'habit-toggle': {
          const [id, i] = arg.split(':');
          habits[id][i].on = !habits[id][i].on;
          return render();
        }
        case 'note-open': return ((noteOpen = arg), renderTranscript());
        case 'note-back': return ((noteOpen = null), renderTranscript());
        case 'note-new': {
          const n = { id: `n${Date.now()}`, title: '', body: '', by: 'you', when: 'just now' };
          notes.unshift(n);
          noteOpen = n.id;
          if (active !== 'view:notes') open('view:notes');
          else render();
          return $('[data-za-note="title"]')?.focus();
        }
        case 'note-del': {
          notes.splice(notes.findIndex((n) => n.id === arg), 1);
          noteOpen = null;
          return render();
        }
        case 'note-ask': {
          const n = notes.find((x) => x.id === arg);
          return send(`Summarize the note “${n.title || 'Untitled'}”`, 'mono:hero');
        }
        case 'flow-open': return ((flowOpen = arg), renderTranscript());
        case 'flow-back': return ((flowOpen = null), renderTranscript());
        case 'flow-toggle': {
          const f = flows.find((x) => x.id === arg);
          f.on = !f.on;
          return renderTranscript();
        }
        case 'flow-run': {
          const f = flows.find((x) => x.id === arg);
          flowRun = { id: f.id, i: 0 };
          renderTranscript();
          const tick = setInterval(() => {
            flowRun.i++;
            if (flowRun.i >= f.steps.length) {
              clearInterval(tick);
              flowRun = null;
              f.runs++;
              notify?.('Workflow finished', `${f.title}: all ${f.steps.length} steps green.`, { icon: 'hero-celebrate' });
              monos?.cheer();
            }
            if (active === 'view:workflows') renderTranscript();
          }, 850);
          return;
        }
        case 'task-start': {
          const t = tasks.find((x) => x.id === arg);
          const s = startSession(t.who, t.title);
          t.col = 'doing';
          t.session = s.id;
          return render();
        }
        case 'task-done': return ((tasks.find((x) => x.id === arg).col = 'done'), render());
        case 'task-reopen': return ((tasks.find((x) => x.id === arg).col = 'todo'), render());
        case 'task-add': {
          const inp = $('[data-za-task-new]');
          const t = inp?.value.trim();
          if (!t) return hint(btn, 'Type a task first.');
          tasks.push({ id: `t${Date.now()}`, title: t, col: 'todo', who: 'blu' });
          render();
          return $('[data-za-task-new]')?.focus();
        }
        case 'set-page': return ((prefs.page = arg), renderTranscript());
        case 'set-toggle': return ((prefs[arg] = prefs[arg] === false ? true : !prefs[arg]), renderTranscript());
        case 'set-can': return ((prefs.can[arg] = prefs.can[arg] === false), renderTranscript());
        case 'set-radio': {
          const [k, v] = arg.split(':');
          prefs[k] = v;
          renderTranscript();
          if (k === 'theme' && v !== 'Light') hint($(`[data-arg="${arg}"]`) || btn, 'The real app follows this setting; the demo stays light.');
          return;
        }
        case 'prov':
          if (prefs.prov[arg] === true) return ((prefs.prov[arg] = false), renderTranscript());
          prefs.prov[arg] = 'busy';
          renderTranscript();
          return setTimeout(() => ((prefs.prov[arg] = true), active === 'view:settings' && renderTranscript()), 900);
        case 'open-iphone': return openWin('iphone');
        case 'nm-sprite': return ((draft.sprite = arg), renderTranscript());
        case 'nm-create': return createMono(btn);
        case 'diff-toggle': {
          const d = it('diff');
          d.closed = !d.closed;
          return renderTranscript();
        }
        case 'files-toggle': {
          const f = it('files');
          f.open = !f.open;
          return renderTranscript();
        }
        case 'files-keep': {
          it('files').state = 'kept';
          notify?.('Changes kept', 'Both files stay on the branch, ready to commit.');
          return renderTranscript();
        }
        case 'files-undo': {
          const c = convs.get(active);
          it('files').state = 'undone';
          c.diff = '+0 -0';
          c.items.push({ who: 'text', text: 'Reverted both files. The branch is back where it started.' });
          return render();
        }
        case 'files-review': {
          const d = it('diff');
          if (d) d.closed = false;
          rightMode = 'changes';
          showRight = true;
          render();
          return $('.za-diffcard')?.scrollIntoView({ block: 'center', behavior: 'smooth' });
        }
        case 'wt': return hint(btn, `Each session runs in its own git worktree of ${project}, so sessions never step on each other.`);
        case 'branch': {
          const b = $('[data-za-branch]').textContent;
          navigator.clipboard?.writeText(b).catch(() => {});
          return hint(btn, `Copied “${b}”`);
        }
        case 'conn': return hasIphone ? (hint(btn, 'Paired with your iPhone (demo). Approvals reach you there too.'), setTimeout(() => openWin('iphone'), 900)) : hint(btn, 'Paired with zptah.app on your phone (demo). Approvals reach you there too.');
        case 'term': return toggleTerm();
        case 'attach': {
          attached = 'screenshot.png';
          const box = $('[data-za-attached]');
          box.replaceChildren(el('span', 'za-att', ic('read', 'ni xs'), attached, A('za-att-x', 'attach-x', null, ic('x', 'ni xs'))));
          box.hidden = false;
          return input.focus();
        }
        case 'attach-x': return ((attached = null), ($('[data-za-attached]').hidden = true));
        case 'newmono': return open('view:newmono');
      }
    }
    function createMono(btn) {
      const name = draft.name.trim();
      if (!name) return hint(btn, 'Give your Mono a name first.');
      const id = `m${Date.now()}`;
      MONO_NAMES[id] = name;
      HELLO[id] = `Hi, I'm ${name}! ${draft.job ? `I'll look after this: ${draft.job}.` : 'Tell me what to look after.'} Give me a habit and I'll run it on time.`;
      habits[id] = [];
      convs.set(`mono:${id}`, { id: `mono:${id}`, kind: 'mono', monoId: id, title: name, sub: 'Mono', items: [{ who: 'mono', text: HELLO[id] }], status: 'idle' });
      const row = el('button', 'za-mono', avatarOf(draft.sprite), el('span', null, name), el('i', 'za-live'));
      row.dataset.zaMono = id;
      row.lastChild.dataset.zaMonoLive = '';
      row.lastChild.hidden = true;
      $('.za-monos').append(row);
      const ir = ios && $('[data-ios-list="monos"]', ios);
      if (ir) {
        const r = el('button', 'ios-row', avatarOf(draft.sprite), el('span', 'ios-row-t', el('b', null, name), el('small', null, 'Idle')), el('span', 'ios-chev', '›'));
        r.dataset.iosChat = `mono:${id}`;
        ir.append(r);
      }
      draft.name = '';
      draft.job = '';
      tabs.splice(tabs.indexOf('view:newmono'), 1);
      open(`mono:${id}`);
      monos?.cheer();
    }
    // The status bar Actions menu runs on the open session (or the latest one).
    async function runAction(kind) {
      const s = sessionFor();
      if (!s) return hint($('[data-za-menu="actions"]'), 'Start a session first: ask a Mono to fix something.');
      if (active !== s.id) open(s.id);
      const step = { test: ['term', 'Run', 'pnpm test', '46 passed'], commit: ['edit', 'Commit', `fix: ${s.title.toLowerCase()}`, s.diff], pr: ['read', 'Open PR', `${s.sub} → main`, '#319'] }[kind];
      const t = await push(s, { who: 'tool', icon: step[0], verb: step[1], arg: step[2], state: 'running' });
      await wait(kind === 'test' ? 1500 : 900);
      t.state = 'done';
      t.meta = step[3];
      if (s.id === active) renderTranscript();
      if (kind === 'pr') notify?.('Pull request opened', `#319 ${s.title} (demo, nothing was pushed).`, { icon: 'hero-celebrate' });
      if (kind === 'test') monos?.cheer();
    }
    // Typing in the demo views (note editor, new Mono form, task input) updates the demo data in place.
    app.addEventListener('input', (e) => {
      const n = e.target.dataset;
      if (n.zaNote) {
        const note = notes.find((x) => x.id === noteOpen);
        if (note) ((note[n.zaNote] = e.target.value), (note.when = 'just now'), (note.by = 'you'));
      }
      if (n.zaNm) draft[n.zaNm] = e.target.value;
    });
    app.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      if (e.target.matches('[data-za-task-new]')) (e.preventDefault(), act('task-add', null, e.target));
      if (e.target.matches('[data-za-nm="name"], [data-za-nm="job"]')) (e.preventDefault(), act('nm-create', null, e.target));
    });
    // A tiny demo terminal with a few scripted commands.
    const termd = $('[data-za-termd]');
    const termOut = $('[data-za-termout]');
    const termLine = (t) => (termOut.append(t + '\n'), (termOut.scrollTop = termOut.scrollHeight));
    function toggleTerm() {
      termd.hidden = !termd.hidden;
      if (!termd.hidden) {
        if (!termOut.textContent) termLine(`Demo terminal in ~/code/${project}. Type help.`);
        $('[data-za-termin]').focus();
      }
    }
    $('[data-za-termform]').addEventListener('submit', async (e) => {
      e.preventDefault();
      const inp = $('[data-za-termin]');
      const cmd = inp.value.trim();
      inp.value = '';
      if (!cmd) return;
      termLine(`$ ${cmd}`);
      const s = sessionFor();
      const out = {
        help: 'Try: ls, git status, git log, pnpm test, whoami, clear',
        ls: 'README.md  package.json  src  test  tsconfig.json',
        whoami: 'demo',
        pwd: `/Users/demo/code/${project}`,
        'git status': `On branch ${s?.sub || 'main'}\nChanges not staged for commit:\n  modified:   ${TASK.file}`,
        'git log': 'a1b2c3d fix: retry failed webhooks\n9f8e7d6 feat: rate-limit the public API\n5c4b3a2 test: fix the flaky sync test',
      }[cmd];
      if (cmd === 'clear') return (termOut.textContent = '');
      if (out) return termLine(out);
      if (/^(pnpm|npm) (run )?test/.test(cmd)) {
        for (const l of ['> acme-web@1.4.0 test', ' ✓ test/webhooks.test.ts (12)', ' ✓ test/sync.test.ts (18)', ' ✓ test/api.test.ts (16)', ' Tests  46 passed (46)']) (await wait(380), termLine(l));
        return;
      }
      termLine(`${cmd.split(' ')[0]}: not in this demo terminal. Type help.`);
    });
    root.addEventListener('click', (e) => {
      const ac = e.target.closest('[data-za-act]');
      // On a phone the sidebar lies over the chat: picking an item in it (not a menu or picker) closes it.
      const pick = isPhone() && e.target.closest('.za-side button:not([aria-haspopup]):not([data-za-menu]), .za-side a');
      if (pick) (app.classList.add('no-side'), root.classList.add('za-noside'));
      if (ac && !ac.disabled) return act(ac.dataset.zaAct, ac.dataset.arg, ac);
      const mb = e.target.closest('[data-za-menu]');
      if (mb) return toggleMenu(mb);
      const cmd = e.target.closest('[data-za-cmd]');
      if (cmd) return (closeMenus(), runCmd(cmd.dataset.zaCmd));
      if (e.target.closest('[data-za-toggle]')) {
        const off = app.classList.toggle('no-side');
        root.classList.toggle('za-noside', off);
        return;
      }
      if (e.target.closest('[data-za-panel]')) {
        showRight = !showRight;
        e.target.closest('[data-za-panel]').setAttribute('aria-pressed', String(showRight));
        return render();
      }
      const rp = e.target.closest('[data-za-rp]');
      if (rp) return ((rightMode = rp.dataset.zaRp), (showRight = true), $('[data-za-panel]')?.setAttribute('aria-pressed', 'true'), render());
      if (e.target.closest('[data-za-back]')) return go(-1);
      if (e.target.closest('[data-za-fwd]')) return go(1);
      if (e.target.closest('[data-za-newmono]')) return open('view:newmono');
      const close_ = e.target.closest('[data-za-close]');
      if (close_) return e.stopPropagation(), close(close_.dataset.zaClose);
      const o = e.target.closest('[data-za-open]');
      if (o) return open(o.dataset.zaOpen);
      const m = e.target.closest('[data-za-mono]');
      if (m) return open(`mono:${m.dataset.zaMono}`);
      const v = e.target.closest('[data-za-view]');
      if (v) return open(`view:${v.dataset.zaView}`);
      const st = e.target.closest('[data-za-start]');
      if (st) {
        const s = startSession('hero', st.dataset.zaStart === 'Failed webhook deliveries are never retried' ? TASK.title : st.dataset.zaStart);
        const ib = inbox.find((i) => i.t === st.dataset.zaStart);
        if (ib) ib.session = s.id;
        return open(s.id);
      }
      if (e.target.closest('[data-za-newsession]')) return (open('mono:hero'), input.focus());
      if (!e.target.closest('.za-tabs, .za-side, .za-main')) return;
      if (e.target.closest('[data-za-attach]')) return act('attach');
      if (e.target.closest('[data-za-files]')) return notify?.('Files', 'The Files tab is the project explorer and editor in the app.');
    });
    // Pickers (model, effort, access): a button with a listbox popover, arrow keys inside.
    $$('[data-za-pick]', app).forEach((btn) => {
      const pop = btn.nextElementSibling;
      const items = () => $$('[role=option]', pop);
      const shut = (focus) => ((pop.hidden = true), btn.setAttribute('aria-expanded', 'false'), focus && btn.focus());
      btn.addEventListener('click', () => {
        const show = pop.hidden;
        $$('.za-pop', app).forEach((p) => (p.hidden = true));
        pop.hidden = !show;
        btn.setAttribute('aria-expanded', String(show));
        if (show) (items().find((i) => i.getAttribute('aria-selected') === 'true') || items()[0]).focus();
      });
      pop.addEventListener('keydown', (e) => {
        const list = items();
        const i = list.indexOf(document.activeElement);
        if (e.key === 'ArrowDown') list[(i + 1) % list.length].focus();
        else if (e.key === 'ArrowUp') list[(i - 1 + list.length) % list.length].focus();
        else if (e.key === 'Enter' || e.key === ' ') document.activeElement.click();
        else if (e.key === 'Escape') shut(true);
        else return;
        e.preventDefault();
        e.stopPropagation();
      });
      pop.addEventListener('click', (e) => {
        const li = e.target.closest('[role=option]');
        if (!li) return;
        items().forEach((o) => o.setAttribute('aria-selected', String(o === li)));
        const kind = btn.dataset.zaPick;
        $(`[data-za-${kind}]`, btn).textContent = li.dataset.val;
        if (kind === 'model') $('[data-za-effort]', btn).textContent = li.dataset.prov === 'codex' ? 'Medium' : 'High';
        if (kind === 'model') {
          state.model = li.dataset.val;
          state.prov = li.dataset.prov;
          btn.firstElementChild.replaceWith(li.querySelector('svg').cloneNode(true));
        }
        if (kind === 'access') state.access = li.dataset.val;
        shut(true);
      });
    });
    document.addEventListener('pointerdown', (e) => !e.target.closest('.za-pick') && $$('.za-pop', app).forEach((p) => (p.hidden = true)));
    $('[data-za-composer]').addEventListener('submit', (e) => {
      e.preventDefault();
      send(input.value);
    });
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        send(input.value);
      }
    });
  }
  function send(text, target = active) {
    text = text.trim();
    if (!text || busy) return;
    if (input) input.value = '';
    if (attached && target === active) {
      text += ` (attached ${attached})`;
      attached = null;
      if (app) $('[data-za-attached]').hidden = true;
    }
    let c = convs.get(target);
    if (!c || c.kind === 'view') c = convs.get('mono:hero');
    if (c.id !== active && app) open(c.id);
    c.items.push({ who: 'user', text });
    monos?.cheer();
    if (c.id === active) renderTranscript();
    if (c.kind === 'mono') monoReply(c, text);
    else {
      busy = true;
      (async () => {
        setThinking(c, true);
        await wait(900);
        setThinking(c, false);
        await stream(c, 'text', 'Noted. I will fold that into this session before I finish.');
        busy = false;
        render();
      })();
    }
  }

  // ---- iPhone app (#212): a navigation stack over the same world ----
  let iosChat = null;
  if (ios) {
    const stack = [];
    const screens = new Map($$('[data-ios-screen]', ios).map((s) => [s.dataset.iosScreen, s]));
    const show = (name, back = false) => {
      screens.forEach((s, n) => {
        if (n === name) {
          s.hidden = false;
          s.classList.remove('in', 'back');
          void s.offsetWidth;
          s.classList.add(back ? 'back' : 'in');
        } else s.hidden = true;
      });
    };
    const go = (name) => (stack.push(name), show(name));
    const back = () => {
      stack.pop();
      show(stack[stack.length - 1] || 'signin', true);
      if (stack[stack.length - 1] !== 'chat') iosChat = null;
    };
    stack.push('signin');
    ios.addEventListener('click', (e) => {
      if (e.target.closest('[data-ios-signin]')) {
        const b = e.target.closest('[data-ios-signin]');
        b.textContent = 'Signing in…';
        setTimeout(() => ((b.textContent = '\u{1F511} Sign in with passkey'), stack.splice(0), go('desktops'), (signedIn = true), (lastPushed = null), renderIos()), 700);
      }
      const g = e.target.closest('[data-ios-go]');
      if (g) {
        if (g.dataset.iosGo === 'desktop-off') return iosToast('build-box is offline', 'Desktop offline');
        go(g.dataset.iosGo);
      }
      if (e.target.closest('[data-ios-back]')) back();
      const cp = e.target.closest('[data-ios-copy]');
      if (cp) (navigator.clipboard?.writeText(cp.dataset.iosCopy).catch(() => {}), iosToast('Copied', 'Fingerprint copied to the clipboard'));
      if (e.target.closest('[data-ios-signout]')) ((signedIn = false), stack.splice(0), stack.push('signin'), show('signin', true));
      const seg = e.target.closest('[data-ios-seg]');
      if (seg) {
        $$('[data-ios-seg]', ios).forEach((o) => o.setAttribute('aria-selected', String(o === seg)));
        $$('[data-ios-list]', ios).forEach((l) => (l.hidden = l.dataset.iosList !== seg.dataset.iosSeg));
      }
      const ch = e.target.closest('[data-ios-chat]');
      if (ch) {
        if (!stack.includes('desktop')) stack.splice(0, stack.length, 'desktops', 'desktop');
        iosChat = ch.dataset.iosChat;
        renderIos();
        go('chat');
      }
      const pu = e.target.closest('[data-ios-push]');
      if (pu && pu.dataset.conv) {
        pu.hidden = true;
        iosChat = pu.dataset.conv;
        if (stack[stack.length - 1] !== 'chat') {
          if (!stack.includes('desktop')) (stack.splice(0), stack.push('desktops'), stack.push('desktop'));
          go('chat');
        }
        renderIos();
      }
    });
    $('[data-ios-composer]', ios).addEventListener('submit', (e) => {
      e.preventDefault();
      const inp = $('[data-ios-input]', ios);
      if (iosChat) send(inp.value, iosChat);
      inp.value = '';
    });
    $('[data-ios-input]', ios).addEventListener('keydown', (e) => e.key === 'Enter' && !e.shiftKey && (e.preventDefault(), e.target.form.requestSubmit()));
  }
  let lastPushed = null;
  let signedIn = false;
  function iosToast(title, body, conv) {
    const p = $('[data-ios-push]', ios);
    if (!p) return;
    p.replaceChildren(el('b', null, title), el('span', null, body));
    p.dataset.conv = conv || '';
    p.hidden = false;
    clearTimeout(p.t);
    p.t = setTimeout(() => (p.hidden = true), 5000);
  }
  function renderIos() {
    if (!ios) return;
    // Sessions list with the app's status labels.
    $('[data-ios-list="sessions"]', ios).replaceChildren(
      ...[...convs.values()].filter((c) => c.kind === 'session').reverse().map((c) => {
        const b = el('button', 'ios-row');
        b.dataset.iosChat = c.id;
        b.append(el('span', 'ios-row-t', el('b', null, c.title), el('small', null, c.sub)), c.status === 'approval' ? el('span', 'ios-orange', 'Needs approval') : c.status === 'running' ? el('span', 'za-spin') : el('span', 'ios-chev', '›'));
        return b;
      }),
    );
    const waiting = pending && convs.get(pending.convId);
    const banner = waiting ? `${waiting.title}: needs approval` : '';
    for (const sel of ['[data-ios-banner]', '[data-ios-banner2]']) {
      const b = $(sel, ios);
      b.textContent = banner;
      b.hidden = !banner;
    }
    if (waiting && signedIn && lastPushed !== waiting.id) {
      lastPushed = waiting.id;
      iosToast(`zptah · ${waiting.title}`, `Run command: ${TASK.command}`, waiting.id);
    }
    if (!iosChat) return;
    const c = convs.get(iosChat);
    $('[data-ios-title]', ios).textContent = c.title;
    const body = $('[data-ios-chat-body]', ios);
    body.replaceChildren(
      ...c.items.filter((i) => ['user', 'mono', 'text', 'thinking', 'tool', 'worked', 'card'].includes(i.who)).map((i) => {
        if (i.who === 'user') return el('div', 'ios-me', i.text);
        if (i.who === 'thinking') return el('div', 'ios-working', '⚙︎ ', i.text === 'Waiting for approval' ? 'Waiting for your approval' : 'Working…');
        if (i.who === 'tool') return el('div', 'ios-tool', `${i.verb} ${i.arg}`);
        if (i.who === 'worked') return el('div', 'ios-tool', '✓ ' + i.text);
        if (i.who === 'card') {
          const s = convs.get(i.session);
          const b = el('button', 'ios-card', el('b', null, s.title), el('small', null, s.sub + ' ›'));
          b.dataset.iosChat = s.id;
          return b;
        }
        return el('div', 'ios-them', ...rich(i.text));
      }),
    );
    body.scrollTop = body.scrollHeight;
    const ap = $('[data-ios-approval]', ios);
    ap.hidden = !(pending && pending.convId === iosChat);
    if (!ap.hidden) {
      const once = el('button', 'ios-btn fill', 'Allow once');
      const deny = el('button', 'ios-btn deny', 'Deny');
      once.addEventListener('click', () => answer(true));
      deny.addEventListener('click', () => answer(false));
      ap.replaceChildren(el('b', null, 'Run command'), el('pre', null, TASK.command), el('div', 'ios-ap-row', deny, once));
    }
  }
  listeners.add(renderIos);

  open('mono:hero');
  return {
    openMono(id, onPhone = false) {
      // Own keys only: `?mono=constructor` or `__proto__` must not resolve through the prototype chain.
      const key = `mono:${Object.hasOwn(MONO_NAMES, id) ? id : 'hero'}`;
      open(key);
      if (ios && onPhone) {
        // Skip the demo sign-in: a deep link lands in the chat, with Back leading to the desktop and its Monos.
        signedIn = true;
        lastPushed = null;
        $('[data-ios-chat="' + key + '"]', ios)?.click();
        iosChat = key;
        renderIos();
      }
    },
    focusInput: () => input?.focus({ preventScroll: true }),
  };
}
