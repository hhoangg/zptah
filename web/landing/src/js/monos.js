// The felt Monos on the desktop. Each Mono runs small scripted behaviours: it walks with a step-and-bob cycle, naps
// with Zzz, waves at a neighbour, high-fives, carries its prop up to a window and works on it, peeks out from behind a
// window edge, and Moss brings the Hero Mono a coffee. They notice the cursor (look at it, follow a slow one for a
// moment, run from a fast drag), can be picked up and dropped (they swing while held and squash when they land), all
// fall asleep when nobody does anything, and celebrate together on events. Clicking a Mono opens its chat.
// With reduced motion nobody walks, climbs or swings and dragging is off; poses and bubbles still change.
import { $$, el } from './dom.js';

const IMG = '/landing/v3';
const SLEEP_AFTER = 45_000;
const HERO_POSE = { idle: 'hero-idle', wave: 'hero-wave', yay: 'hero-celebrate', sleep: 'hero-sleeping', work: 'hero-working-laptop', think: 'hero-thinking', coffee: 'hero-coffee' };
const WORK = { tess: 'Pointing at the bug…', vio: 'Reviewing this diff…', sunny: 'Tightening the build…', blu: 'Ticking boxes…', moss: 'Watching the logs…' };
const GAP = 100;
const FLOOR_LIFT = 74;

export function initMonos({ reduced, phone, onChat, wins }) {
  const floor = document.querySelector('.floor');
  const all = $$('.mono', floor).map((node, i) => {
    const img = node.querySelector('img');
    // Facing lives on a wrapper so the image keeps its own transform for the bob, squash and tilt animations.
    const bd = el('span', 'bd');
    img.replaceWith(bd);
    bd.append(img);
    const hero = node.classList.contains('hero');
    return {
      node, img, bd, hero,
      id: node.dataset.mono,
      name: node.dataset.name,
      color: hero ? 'pink' : img.getAttribute('src').match(/crew-(\w+)\.webp/)[1],
      x: 0, y: 0, face: 1,
      speed: hero ? 58 : 40 + i * 5,
      act: 0, // bumped to cancel whatever the Mono was doing
      mode: 'idle',
      busyUntil: 0,
    };
  });
  const hero = all.find((m) => m.hero);
  const crew = all.filter((m) => !m.hero);
  const byId = Object.fromEntries(all.map((m) => [m.id, m]));
  let lastInput = Date.now();
  let asleep = false;
  let working = false;
  const still = () => reduced.matches || phone.matches;

  const src = (m, p) => `${IMG}/${m.hero ? HERO_POSE[p] || HERO_POSE.idle : p === 'idle' || p === 'work' ? `crew-${m.color}` : `crew-${m.color}-${p}`}.webp`;
  // Extra poses load once the page is idle, so a pose change never flashes.
  setTimeout(() => all.forEach((m) => (m.hero ? Object.keys(HERO_POSE) : ['wave', 'sleep']).forEach((p) => (new Image().src = src(m, p)))), 3000);
  function pose(m, p) {
    if (m.node.dataset.pose === p) return;
    m.node.dataset.pose = p;
    const next = src(m, p);
    if (!m.img.src.endsWith(next)) {
      const pre = new Image();
      pre.src = next;
      pre.decode().then(() => m.node.dataset.pose === p && (m.img.src = next), () => {});
    }
    m.node.querySelector('.zz')?.remove();
    if (p !== 'sleep') return;
    const z = el('span', 'zz');
    z.setAttribute('aria-hidden', 'true');
    z.append(el('i', '', 'z'), el('i', '', 'z'), el('i', '', 'Z'));
    m.node.append(z);
  }
  const width = () => floor.clientWidth;
  const size = (m) => m.node.offsetWidth || 72;
  const dockHalf = () => (document.querySelector('.dock')?.offsetWidth || 480) / 2 + 30;
  function put(m) {
    m.node.style.transform = `translate(${Math.round(m.x)}px, ${Math.round(-m.y)}px)`;
    m.node.style.setProperty('--face', m.face);
  }
  const faceTo = (m, x) => Math.abs(x - m.x) > 4 && ((m.face = x < m.x ? -1 : 1), put(m));
  function state(m, s) {
    m.mode = s;
    m.node.dataset.mode = s;
  }
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const begin = (m) => ++m.act;
  const live = (m, t) => m.act === t;

  // The floor is split by the dock: a Mono stays on its side unless it is carried across.
  const side = (x) => (x + 36 < width() / 2 ? -1 : 1);
  function clampSide(m, x) {
    const w = width();
    const mid = w / 2;
    const s = side(m.x);
    return s < 0 ? Math.max(110, Math.min(mid - dockHalf() - size(m), x)) : Math.max(mid + dockHalf(), Math.min(w - size(m) - 110, x));
  }
  const crowded = (m, x, d = 90) => all.some((o) => o !== m && !o.node.hidden && o.y === 0 && Math.abs((o.goal ?? o.x) - x) < d + Math.max(0, size(o) - 72));

  function layout() {
    const w = width();
    if (phone.matches) {
      hero.x = w - 110;
      put(hero);
      return;
    }
    const slots = (from, to) => Array.from({ length: Math.max(0, Math.floor((to - from) / GAP) + 1) }, (_, i) => from + i * GAP);
    // The Hero Mono is wider than the crew, so the slots after its own start a little further out.
    const right = slots(w / 2 + dockHalf(), w - 100).map((x, i) => (i ? x + 40 : x)).filter((x) => x <= w - 100);
    const left = slots(120, w / 2 - dockHalf() - 80).reverse();
    for (const m of all) (begin(m), (m.goal = null), (m.y = 0), m.node.classList.remove('glide', 'held', 'poof'));
    hero.x = right.shift() ?? w - 140;
    put(hero);
    const free = [];
    for (let i = 0; i < Math.max(left.length, right.length); i++) free.push(...[left[i], right[i]].filter((x) => x !== undefined));
    // Moss gets the first slot on the Hero Mono's side, so it can bring the coffee over without crossing the dock.
    const order = crew.filter((m) => m.id !== 'moss');
    if (byId.moss) order.splice(1, 0, byId.moss);
    order.forEach((m, i) => {
      m.node.hidden = free[i] === undefined;
      m.x = free[i] ?? 0;
      m.face = m.x < w / 2 ? 1 : -1;
      state(m, 'idle');
      put(m);
    });
  }

  function say(m, text, ms = 2400) {
    m.node.querySelector('.say')?.remove();
    const b = el('span', 'say', text);
    b.setAttribute('aria-hidden', 'true');
    m.node.append(b);
    m.node.classList.add('front');
    clearTimeout(m.sayT);
    m.sayT = setTimeout(() => (b.remove(), m.node.classList.remove('front')), ms);
  }
  function burst(x, y, text) {
    const b = el('span', 'burst', text);
    b.setAttribute('aria-hidden', 'true');
    b.style.left = `${Math.round(x)}px`;
    b.style.bottom = `${Math.round(FLOOR_LIFT + 70 + y)}px`;
    floor.append(b);
    setTimeout(() => b.remove(), 1100);
  }

  // ---- Movement: one rAF loop that runs only while someone walks or falls.
  let raf = 0;
  let last = 0;
  function frame(now) {
    const dt = Math.min(64, now - last) / 1000;
    last = now;
    let moving = false;
    for (const m of all) {
      if (m.mode === 'fall') {
        moving = true;
        m.vy -= 2600 * dt;
        m.y = Math.max(0, m.y + m.vy * dt);
        m.x += m.vx * dt;
        // Bounce off the screen edges instead of flying away.
        if (m.x < 20 || m.x > width() - size(m) - 20) (m.x = Math.max(20, Math.min(width() - size(m) - 20, m.x)), (m.vx = -m.vx * 0.5));
        m.vx *= 0.96;
        m.node.style.rotate = `${Math.max(-25, Math.min(25, m.vx / 30))}deg`;
        put(m);
        if (m.y === 0) land(m);
        continue;
      }
      if (m.goal == null) continue;
      const d = m.goal - m.x;
      if (Math.abs(d) < 2) {
        m.x = m.goal;
        m.goal = null;
        m.node.classList.remove('walking', 'running');
        put(m);
        m.arrive?.();
        continue;
      }
      moving = true;
      m.x += Math.sign(d) * Math.min(Math.abs(d), (m.run ? m.speed * 4 : m.speed) * dt);
      m.face = d < 0 ? -1 : 1;
      put(m);
    }
    raf = moving ? requestAnimationFrame(frame) : 0;
  }
  const loop = () => raf || ((last = performance.now()), (raf = requestAnimationFrame(frame)));

  // Walks to x; resolves true on arrival, false when something else took over.
  function walkTo(m, x, run = false) {
    const t = m.act;
    if (still()) return Promise.resolve(false);
    m.goal = x;
    m.run = run;
    state(m, 'walk');
    m.node.classList.add('walking');
    m.node.classList.toggle('running', run);
    loop();
    return new Promise((r) => (m.arrive = () => ((m.arrive = null), r(live(m, t)))));
  }
  function stop(m) {
    begin(m);
    m.goal = null;
    m.arrive?.();
    m.node.classList.remove('walking', 'running', 'work', 'glide');
    if (m.y > 0 && m.mode !== 'held') return home(m);
    state(m, 'idle');
    if (!(m.hero && working)) pose(m, 'idle');
  }

  // Back down to the floor from a window: fade out, reappear at a free spot.
  async function home(m) {
    const t = begin(m);
    m.node.classList.add('poof');
    await wait(260);
    if (!live(m, t)) return;
    m.node.classList.remove('glide');
    m.y = 0;
    let x = clampSide(m, m.homeX ?? m.x);
    for (let i = 0; crowded(m, x) && i < 8; i++) x = clampSide(m, x + (i % 2 ? -1 : 1) * GAP * (i + 1));
    m.x = x;
    m.node.style.removeProperty('rotate');
    put(m);
    await wait(30);
    m.node.classList.remove('poof');
    state(m, 'idle');
    pose(m, 'idle');
  }

  function land(m) {
    m.node.style.removeProperty('rotate');
    state(m, 'idle');
    m.node.classList.remove('held');
    m.node.classList.add('land');
    setTimeout(() => m.node.classList.remove('land'), 500);
    pose(m, m.hero && working ? 'work' : 'idle');
    say(m, ['Oof!', 'Again!', 'Boing!', 'Wheee… oh.'][Math.floor(Math.random() * 4)], 1400);
    m.busyUntil = Date.now() + 1800;
    // Dropped on the dock or among others: wander to a free spot on the nearest side.
    setTimeout(() => {
      if (m.mode !== 'idle') return;
      const mid = width() / 2;
      m.x = Math.max(60, Math.min(width() - size(m) - 60, m.x));
      let x = m.x;
      if (Math.abs(x + size(m) / 2 - mid) < dockHalf() + size(m) / 2) x = x + size(m) / 2 < mid ? mid - dockHalf() - size(m) : mid + dockHalf();
      x = clampSide(m, x);
      for (let i = 0; crowded(m, x) && i < 8; i++) x = clampSide(m, x + (i % 2 ? -1 : 1) * GAP * (i + 1));
      if (Math.abs(x - m.x) > 3) walkTo(m, x).then((ok) => ok && state(m, 'idle'));
    }, 600);
  }

  // ---- Behaviours. Each one checks `live` after every await so a drag or a click can interrupt it.
  const free = (m) => !m.node.hidden && m.mode === 'idle' && m.y === 0 && m.busyUntil < Date.now() && !(m.hero && working);
  const nearest = (m, pred = free) => all.filter((o) => o !== m && pred(o) && side(o.x) === side(m.x)).sort((a, b) => Math.abs(a.x - m.x) - Math.abs(b.x - m.x))[0];

  async function stroll(m) {
    let x = clampSide(m, m.x + (Math.random() * 160 + 60) * (Math.random() < 0.5 ? -1 : 1));
    if (crowded(m, x)) return;
    begin(m);
    if (await walkTo(m, x)) state(m, 'idle');
  }

  async function nap(m) {
    const t = begin(m);
    state(m, 'nap');
    pose(m, 'sleep');
    await wait(7000 + Math.random() * 7000);
    if (!live(m, t) || asleep) return;
    pose(m, 'idle');
    state(m, 'idle');
    m.node.classList.add('stretch');
    setTimeout(() => m.node.classList.remove('stretch'), 700);
  }

  async function waveAt(m) {
    const o = nearest(m);
    if (!o || Math.abs(o.x - m.x) > 320) return;
    const t = begin(m);
    const u = begin(o);
    state(m, 'wave');
    state(o, 'wave');
    faceTo(m, o.x);
    pose(m, 'wave');
    say(m, `Hi ${o.name.split(' ')[0]}!`, 1600);
    await wait(700);
    if (!live(o, u)) return live(m, t) && stop(m);
    faceTo(o, m.x);
    pose(o, 'wave');
    say(o, ['Hey!', 'Hiya!', 'o/'][Math.floor(Math.random() * 3)], 1400);
    await wait(1500);
    if (live(m, t)) stop(m);
    if (live(o, u)) stop(o);
  }

  async function highFive(m) {
    const o = nearest(m);
    if (!o || Math.abs(o.x - m.x) > 340) return;
    const t = begin(m);
    const u = begin(o);
    const [a, b] = m.x < o.x ? [m, o] : [o, m];
    const mid = (a.x + b.x) / 2;
    say(m, 'High five!', 1500);
    // Stand palm to palm: a little overlap of the mittens, never of the bodies.
    const meet = await Promise.all([walkTo(a, mid - size(a) + 10), walkTo(b, mid - 10)]);
    if (!meet.every(Boolean) || !live(m, t) || !live(o, u)) return (live(m, t) && stop(m), live(o, u) && stop(o));
    faceTo(a, b.x);
    faceTo(b, a.x);
    for (const p of [a, b]) (state(p, 'wave'), pose(p, 'wave'), p.node.classList.add('hop1'));
    await wait(260);
    burst(mid - 10, 0, '✋');
    await wait(900);
    for (const p of [a, b]) p.node.classList.remove('hop1');
    if (live(m, t)) stop(m);
    if (live(o, u)) stop(o);
    await wait(300);
    if (live(a, a.act)) stroll(a);
  }

  // Moss (the one with the mug) walks over to the Hero Mono and hands it a coffee.
  async function coffee() {
    const m = byId.moss;
    if (!m || !free(m) || !free(hero) || side(m.x) !== side(hero.x)) return;
    const t = begin(m);
    const h = begin(hero);
    const back = m.x;
    say(m, 'Coffee, Hero?', 1600);
    const by = hero.x + (m.x < hero.x ? -size(m) + 6 : size(hero) - 6);
    if (!(await walkTo(m, by)) || !live(hero, h)) return live(m, t) && stop(m);
    faceTo(m, hero.x);
    faceTo(hero, m.x);
    m.node.classList.add('give');
    await wait(500);
    if (!live(hero, h) || !live(m, t)) return;
    m.node.classList.remove('give');
    state(hero, 'coffee');
    pose(hero, 'coffee');
    say(hero, 'Thanks, Moss! ☕', 2000);
    hero.node.classList.add('hop1');
    setTimeout(() => hero.node.classList.remove('hop1'), 500);
    await wait(1200);
    if (live(m, t) && (await walkTo(m, clampSide(m, back)))) state(m, 'idle');
    await wait(4500);
    if (live(hero, h)) stop(hero);
  }

  // A crew Mono carries its prop up onto the title bar of the top window and works on it for a while.
  async function workOnWindow(m) {
    const top = wins()[0];
    if (!top) return;
    const r = top.getBoundingClientRect();
    const f = floor.getBoundingClientRect();
    if (r.width < 320 || r.bottom > f.bottom - FLOOR_LIFT - 40) return;
    // On the title bar when there is room above the window, otherwise hanging on to its bottom edge, in front.
    const onTop = r.top >= 110;
    const t = begin(m);
    m.homeX = m.x;
    const spot = r.left - f.left + 90 + Math.random() * (r.width - 260);
    say(m, 'Going up!', 1200);
    if (!(await walkTo(m, clampSide(m, spot)))) return;
    // A hop up with an overshoot; the glide class animates the transform.
    m.node.classList.add('glide');
    m.x = spot;
    m.y = onTop ? f.bottom - FLOOR_LIFT - r.top + 4 : f.bottom - FLOOR_LIFT - r.bottom - size(m) * 0.55;
    m.node.classList.toggle('front', !onTop);
    state(m, 'work');
    put(m);
    await wait(650);
    if (!live(m, t)) return;
    m.node.classList.add('work');
    say(m, WORK[m.id] || 'Working…', 2600);
    await wait(5500 + Math.random() * 3000);
    if (!live(m, t)) return;
    m.node.classList.remove('work');
    say(m, ['Done!', 'Shipped.', 'All good.'][Math.floor(Math.random() * 3)], 1200);
    await wait(900);
    if (live(m, t)) home(m);
  }

  // Peek out from behind the left or right edge of a window, then hide again.
  async function peek(m) {
    const ws = wins();
    const w = ws[Math.floor(Math.random() * Math.min(2, ws.length))];
    if (!w) return;
    const r = w.getBoundingClientRect();
    const f = floor.getBoundingClientRect();
    const fromLeft = Math.random() < 0.5 ? r.left > 120 : r.right > f.width - 120;
    const sz = size(m);
    const y = f.bottom - FLOOR_LIFT - (r.top + r.height * (0.45 + Math.random() * 0.3));
    if (y < 40 || r.height < 260) return;
    const t = begin(m);
    m.homeX = m.x;
    m.node.classList.add('poof');
    await wait(260);
    if (!live(m, t)) return;
    state(m, 'peek');
    m.node.classList.add('behind');
    m.y = y;
    m.x = fromLeft ? r.left - f.left : r.right - f.left - sz;
    m.face = fromLeft ? 1 : -1;
    put(m);
    await wait(40);
    m.node.classList.remove('poof');
    m.node.classList.add('glide');
    m.x += fromLeft ? -sz * 0.55 : sz * 0.55;
    put(m);
    await wait(900);
    await wait(2200);
    if (!live(m, t)) return;
    m.x -= fromLeft ? -sz * 0.55 : sz * 0.55;
    put(m);
    await wait(650);
    m.node.classList.remove('behind');
    if (live(m, t)) home(m);
  }

  const ACTIONS = [
    [stroll, 5],
    [nap, 1],
    [waveAt, 2],
    [highFive, 1],
    [workOnWindow, 1.2],
    [peek, 1.2],
  ];
  function pick() {
    const sum = ACTIONS.reduce((s, [, w]) => s + w, 0);
    let r = Math.random() * sum;
    for (const [f, w] of ACTIONS) if ((r -= w) < 0) return f;
    return stroll;
  }

  setInterval(() => {
    if (document.hidden) return;
    if (!asleep && Date.now() - lastInput > SLEEP_AFTER && !working && !dragging) return sleepAll();
    if (asleep || still()) return;
    const idle = crew.filter(free);
    if (idle.length && Math.random() < 0.55) {
      const m = idle[Math.floor(Math.random() * idle.length)];
      pick()(m);
    }
    if (Math.random() < 0.06) coffee();
    else if (free(hero) && Math.random() < 0.1) stroll(hero);
  }, 2200);

  function sleepAll() {
    asleep = true;
    for (const m of all) {
      stop(m);
      state(m, 'sleep');
      pose(m, 'sleep');
    }
    hero.node.setAttribute('aria-label', 'Hero Mono, asleep: wake it and chat');
  }
  function wake(greet = false) {
    lastInput = Date.now();
    if (!asleep) return;
    asleep = false;
    hero.node.setAttribute('aria-label', 'Hero Mono: say hi and chat');
    all.forEach((m, i) =>
      setTimeout(() => {
        // Only Monos still asleep wake up here; one already picked up or poked keeps what it is doing.
        if (asleep || m.mode !== 'sleep') return;
        state(m, 'idle');
        pose(m, m.hero ? 'wave' : 'idle');
        m.node.classList.add('stretch');
        setTimeout(() => m.node.classList.remove('stretch'), 700);
      }, i * 160),
    );
    if (greet) say(hero, "I'm up! I'm up!");
    hero.busyUntil = Date.now() + 1500;
    setTimeout(() => hero.node.dataset.pose === 'wave' && pose(hero, working ? 'work' : 'idle'), 1600);
  }
  for (const ev of ['keydown', 'pointerdown', 'wheel']) addEventListener(ev, () => wake(), { passive: true });

  // ---- The cursor: Monos nearby look at it; a slow cursor gets followed for a moment, a fast one scares them off.
  let px = 0;
  let pt = 0;
  let followT = 0;
  addEventListener(
    'pointermove',
    (e) => {
      wake();
      if (still() || asleep || dragging || e.pointerType === 'touch') return;
      const now = performance.now();
      const speed = pt ? Math.abs(e.clientX - px) / Math.max(1, now - pt) : 0;
      px = e.clientX;
      pt = now;
      const f = floor.getBoundingClientRect();
      if (e.clientY < f.top - 160) return;
      const x = e.clientX - f.left;
      for (const m of all) {
        if (m.node.hidden || m.y > 0) continue;
        const cx = m.x + size(m) / 2;
        const d = Math.abs(x - cx);
        if (m.mode === 'idle' && d < 280) {
          m.face = x < cx ? -1 : 1;
          m.node.style.setProperty('--look', `${Math.max(-6, Math.min(6, (x - cx) / 30))}deg`);
          put(m);
        }
        if (speed > 2.2 && d < 130 && ['idle', 'walk'].includes(m.mode) && m.busyUntil < Date.now()) flee(m, x);
      }
      clearTimeout(followT);
      followT = setTimeout(() => follow(x), 900);
    },
    { passive: true },
  );
  async function flee(m, x) {
    begin(m);
    m.busyUntil = Date.now() + 3000;
    say(m, ['Eep!', 'Whoa!', 'Too fast!'][Math.floor(Math.random() * 3)], 1100);
    const away = clampSide(m, m.x + (m.x + size(m) / 2 < x ? -170 : 170));
    if (await walkTo(m, away, true)) {
      state(m, 'idle');
      m.node.classList.add('land');
      setTimeout(() => m.node.classList.remove('land'), 500);
    }
  }
  // The cursor rested near the floor: the closest idle Mono trots after it for a few seconds.
  async function follow(x) {
    const m = all.filter((o) => free(o) && Math.abs(o.x + size(o) / 2 - x) < 260).sort((a, b) => Math.abs(a.x - x) - Math.abs(b.x - x))[0];
    if (!m || Math.abs(m.x + size(m) / 2 - x) < 50 || Math.random() < 0.4) return;
    begin(m);
    m.busyUntil = Date.now() + 5000;
    const to = clampSide(m, x - size(m) / 2);
    if (crowded(m, to, 70)) return;
    if (await walkTo(m, to)) {
      state(m, 'idle');
      say(m, ['What’s that?', 'Ooh, shiny.', 'Hello, cursor!'][Math.floor(Math.random() * 3)], 1400);
    }
  }

  // ---- Pick up and drop. A press that never moves is a click and opens the chat.
  let dragging = null;
  for (const m of all) {
    m.node.addEventListener('pointerdown', (e) => {
      if (still() || e.button !== 0) return;
      const f = floor.getBoundingClientRect();
      const start = { x: e.clientX, y: e.clientY, mx: m.x, my: m.y, t: performance.now() };
      let moved = false;
      let vx = 0;
      let vy = 0;
      let lx = e.clientX;
      let ly = e.clientY;
      let lt = start.t;
      const move = (ev) => {
        if (!moved && Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < 6) return;
        if (!moved) {
          moved = true;
          dragging = m;
          stop(m);
          begin(m);
          m.node.classList.remove('behind', 'glide', 'poof', 'work');
          state(m, 'held');
          m.node.classList.add('held', 'front');
          pose(m, m.hero ? 'yay' : 'wave');
          say(m, ['Wheee!', 'Put me down!', 'Up we go!'][Math.floor(Math.random() * 3)], 1600);
          m.node.setPointerCapture(e.pointerId);
        }
        const now = performance.now();
        const dt = Math.max(1, now - lt);
        vx = vx * 0.6 + ((ev.clientX - lx) / dt) * 1000 * 0.4;
        vy = vy * 0.6 + ((ly - ev.clientY) / dt) * 1000 * 0.4;
        lx = ev.clientX;
        ly = ev.clientY;
        lt = now;
        m.x = Math.max(0, Math.min(f.width - size(m), start.mx + ev.clientX - start.x));
        m.y = Math.max(0, Math.min(f.bottom - FLOOR_LIFT - 60, start.my + start.y - ev.clientY));
        m.node.style.rotate = `${Math.max(-28, Math.min(28, -vx / 40))}deg`;
        put(m);
      };
      const up = () => {
        removeEventListener('pointermove', move);
        removeEventListener('pointerup', up);
        removeEventListener('pointercancel', up);
        if (!moved) return;
        dragging = null;
        m.node.classList.remove('front');
        m.suppressClick = true;
        setTimeout(() => (m.suppressClick = false), 0);
        m.vx = Math.max(-900, Math.min(900, vx));
        m.vy = Math.max(-200, Math.min(900, vy));
        state(m, 'fall');
        loop();
      };
      addEventListener('pointermove', move);
      addEventListener('pointerup', up);
      addEventListener('pointercancel', up);
    });

    const hi = () => {
      const wasAsleep = asleep;
      wake();
      if (dragging || m.mode === 'held' || m.mode === 'fall') return;
      if (!['idle', 'walk', 'nap', 'sleep'].includes(m.mode)) return m.hero || say(m, `${m.name} is busy. Click to chat.`, 1600);
      stop(m);
      if (!(m.hero && working)) pose(m, 'wave');
      say(m, m.hero ? (wasAsleep ? 'Mmh? Oh, hi!' : 'Hi! Click to chat.') : `Hi, I'm ${m.name}!`);
      m.busyUntil = Date.now() + 2500;
    };
    const bye = () => m.node.dataset.pose === 'wave' && m.mode === 'idle' && setTimeout(() => m.node.dataset.pose === 'wave' && m.mode === 'idle' && pose(m, m.hero && working ? 'work' : 'idle'), 700);
    m.node.addEventListener('pointerenter', hi);
    m.node.addEventListener('focus', hi);
    m.node.addEventListener('pointerleave', bye);
    m.node.addEventListener('blur', bye);
    m.node.addEventListener('click', (e) => (m.suppressClick ? e.preventDefault() : onChat(m.id)));
  }

  layout();
  let rz = 0;
  addEventListener('resize', () => (clearTimeout(rz), (rz = setTimeout(layout, 150))));
  phone.addEventListener('change', layout);

  async function celebrate(text) {
    wake();
    stop(hero);
    state(hero, 'yay');
    pose(hero, 'yay');
    say(hero, text, 2600);
    hero.busyUntil = Date.now() + 2800;
    // Everyone on the floor turns to the Hero Mono and jumps, one after another.
    all.forEach((m, i) => {
      if (m.node.hidden || m.mode === 'held') return;
      if (!m.hero) (stop(m), faceTo(m, hero.x), pose(m, 'wave'), state(m, 'yay'));
      setTimeout(() => m.node.classList.add('yay'), i * 90);
    });
    if (!still()) for (let i = 0; i < 5; i++) setTimeout(() => burst(hero.x + size(hero) / 2 + (Math.random() - 0.5) * 140, 30 + Math.random() * 40, ['★', '✦', '🎉'][i % 3]), i * 180);
    await wait(2600);
    for (const m of all) {
      m.node.classList.remove('yay');
      if (m.mode === 'yay') (state(m, 'idle'), pose(m, m.hero && working ? 'work' : 'idle'));
    }
  }

  return {
    say: (text) => say(hero, text),
    celebrate,
    cheer() {
      crew.forEach((m, i) => setTimeout(() => m.node.classList.add('yay'), i * 80));
      setTimeout(() => crew.forEach((m) => m.node.classList.remove('yay')), 1400);
    },
    work(on) {
      working = on;
      wake();
      if (on) {
        stop(hero);
        state(hero, 'busy');
        pose(hero, 'work');
        say(hero, 'Building…', 1800);
      } else if (hero.node.dataset.pose === 'work') (state(hero, 'idle'), pose(hero, 'idle'));
    },
    wake() {
      lastInput = 0;
      asleep = true;
      wake(true);
      crew.forEach((m) => say(m, 'Morning!', 1600));
    },
  };
}
