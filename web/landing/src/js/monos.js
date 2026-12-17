// The felt Monos on the desktop. The Hero Mono idles above the dock, waves when pointed at, works on its laptop while
// the terminal builds, celebrates events and falls asleep when nobody does anything for a while. The crew strolls along
// the bottom and now and then climbs onto the top window's title bar to peek in. Clicking any Mono opens its chat.
// With reduced motion nobody walks or climbs; poses still change.
import { $$, el } from './dom.js';

const IMG = '/landing/v3';
const SLEEP_AFTER = 45_000;
const POSE = { idle: 'hero-idle', wave: 'hero-wave', yay: 'hero-celebrate', sleep: 'hero-sleeping', work: 'hero-working-laptop', think: 'hero-thinking' };
const LINES = ['Psst. Try ⌘K.', 'Nice window!', 'Is CI green yet?', 'I tidied your branches.', 'Need a worktree?', 'Just peeking!'];

export function initMonos({ reduced, phone, onChat, wins }) {
  const floor = document.querySelector('.floor');
  const all = $$('.mono', floor).map((node, i) => ({
    node,
    hero: node.classList.contains('hero'),
    id: node.dataset.mono,
    name: node.dataset.name,
    x: 0,
    target: null,
    speed: node.classList.contains('hero') ? 60 : 34 + i * 6,
    busy: 0,
  }));
  const hero = all.find((m) => m.hero);
  const crew = all.filter((m) => !m.hero);
  const heroImg = hero.node.querySelector('img');
  let last = performance.now();
  let lastInput = Date.now();
  let asleep = false;
  let working = false;
  let raf = 0;

  // Preload the poses after the page is idle, so a pose change never flashes.
  setTimeout(() => Object.values(POSE).forEach((p) => (new Image().src = `${IMG}/${p}.webp`)), 2500);

  const width = () => floor.clientWidth;
  const size = (m) => m.node.offsetWidth || 80;
  const put = (m) => m.node.style.setProperty('--mx', `${Math.round(m.x)}px`);
  function pose(p) {
    if (hero.node.dataset.pose === p) return;
    hero.node.dataset.pose = p;
    heroImg.src = `${IMG}/${POSE[p]}.webp`;
    hero.node.querySelector('.zz')?.remove();
    if (p === 'sleep') hero.node.append(Object.assign(el('span', 'zz', 'z'), { ariaHidden: 'true' }));
  }

  // Slots left and right of the dock (the middle of the screen), 100px apart. The Hero Mono takes the first slot on the
  // right; the crew fills the rest. A Mono without a slot (a narrow screen) waits off stage instead of overlapping.
  const GAP = 100;
  function layout() {
    const w = width();
    if (phone.matches) {
      hero.x = w - 110;
      put(hero);
      return;
    }
    const dock = (document.querySelector('.dock')?.offsetWidth || 480) / 2 + 30;
    const slots = (from, to) => Array.from({ length: Math.max(0, Math.floor((to - from) / GAP) + 1) }, (_, i) => from + i * GAP);
    const right = slots(w / 2 + dock, w - 100);
    const left = slots(120, w / 2 - dock - 80).reverse();
    hero.x = right.shift() ?? w - 140;
    put(hero);
    const free = [];
    for (let i = 0; i < Math.max(left.length, right.length); i++) free.push(...[left[i], right[i]].filter((x) => x !== undefined));
    crew.forEach((m, i) => {
      m.node.hidden = free[i] === undefined;
      m.x = free[i] ?? 0;
      m.target = null;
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

  function frame(now) {
    const dt = Math.min(64, now - last) / 1000;
    last = now;
    let moving = false;
    for (const m of all) {
      if (m.target === null) continue;
      const d = m.target - m.x;
      if (Math.abs(d) < 2) {
        m.target = null;
        m.node.classList.remove('walking');
        continue;
      }
      moving = true;
      m.x += Math.sign(d) * Math.min(Math.abs(d), m.speed * dt);
      m.node.classList.toggle('left', d < 0);
      put(m);
    }
    raf = moving ? requestAnimationFrame(frame) : 0;
  }
  const loop = () => {
    if (!raf) {
      last = performance.now();
      raf = requestAnimationFrame(frame);
    }
  };

  function stroll(m) {
    if (reduced.matches || phone.matches || asleep || m.busy > Date.now() || m.perched || (m.hero && working) || m.target !== null) return;
    const w = width();
    const lo = 120;
    const hi = w - size(m) - 130;
    const step = (Math.random() * 0.25 + 0.08) * (hi - lo) * (Math.random() < 0.5 ? -1 : 1);
    const t = Math.max(lo, Math.min(hi, m.x + step));
    if (m.node.hidden || Math.sign(t - width() / 2) !== Math.sign(m.x - width() / 2)) return;
    // Keep off the dock in the middle of the screen.
    if (Math.abs(t - width() / 2) < (document.querySelector('.dock')?.offsetWidth || 480) / 2 + 30) return;
    // Never walk into another Mono: skip a target that ends within 90px of where someone stands or is heading.
    if (all.some((o) => o !== m && Math.abs((o.target ?? o.x) - t) < 95)) return;
    m.target = t;
    m.node.classList.add('walking');
    loop();
  }
  function stop(m) {
    m.target = null;
    m.node.classList.remove('walking');
  }

  // A crew Mono climbs onto the title bar of the top window, says something and climbs back down.
  function perch() {
    if (reduced.matches || phone.matches || asleep) return;
    const top = wins()[0];
    const m = crew.filter((c) => !c.perched && c.busy < Date.now())[Math.floor(Math.random() * crew.length)];
    if (!top || !m) return;
    const r = top.getBoundingClientRect();
    const f = floor.getBoundingClientRect();
    if (r.top < 120) return;
    stop(m);
    m.perched = true;
    const x = r.right - 150 - Math.random() * Math.max(0, r.width - 300);
    m.node.classList.add('peek');
    m.node.style.setProperty('--mx', `${Math.round(x - f.left)}px`);
    m.node.style.bottom = `${Math.round(f.bottom - r.top - 6)}px`;
    setTimeout(() => say(m, LINES[Math.floor(Math.random() * LINES.length)]), 700);
    setTimeout(() => {
      m.node.style.bottom = '';
      put(m);
      setTimeout(() => (m.node.classList.remove('peek'), (m.perched = false)), 700);
    }, 6000);
  }

  setInterval(() => {
    if (!asleep && Date.now() - lastInput > SLEEP_AFTER && !working) {
      asleep = true;
      all.forEach(stop);
      pose('sleep');
      hero.node.setAttribute('aria-label', 'Hero Mono, asleep: wake it and chat');
      return;
    }
    for (const m of all) if (Math.random() < (m.hero ? 0.12 : 0.3)) stroll(m);
    if (Math.random() < 0.12) perch();
  }, 2600);

  function wake(greet = false) {
    lastInput = Date.now();
    if (!asleep) return;
    asleep = false;
    hero.node.setAttribute('aria-label', 'Hero Mono: say hi and chat');
    pose('wave');
    if (greet) say(hero, "I'm up! I'm up!");
    hero.busy = Date.now() + 1500;
    setTimeout(() => hero.node.dataset.pose === 'wave' && pose('idle'), 1600);
  }
  for (const ev of ['pointermove', 'keydown', 'pointerdown', 'wheel']) addEventListener(ev, () => wake(), { passive: true });

  for (const m of all) {
    const hi = () => {
      const wasAsleep = asleep;
      wake();
      stop(m);
      if (m.hero) {
        if (!working && !wasAsleep) pose('wave');
        say(m, wasAsleep ? 'Mmh? Oh, hi!' : 'Hi! Click to chat.');
      } else say(m, `Hi, I'm ${m.name}!`);
      m.busy = Date.now() + 2500;
    };
    const bye = () => m.hero && hero.node.dataset.pose === 'wave' && setTimeout(() => hero.node.dataset.pose === 'wave' && pose('idle'), 600);
    m.node.addEventListener('pointerenter', hi);
    m.node.addEventListener('focus', hi);
    m.node.addEventListener('pointerleave', bye);
    m.node.addEventListener('blur', bye);
    m.node.addEventListener('click', () => onChat(m.id));
  }

  layout();
  let rz = 0;
  addEventListener('resize', () => (clearTimeout(rz), (rz = setTimeout(layout, 150))));
  phone.addEventListener('change', layout);

  return {
    say: (text) => say(hero, text),
    celebrate(text) {
      wake();
      stop(hero);
      pose('yay');
      say(hero, text, 2600);
      hero.busy = Date.now() + 2800;
      all.forEach((m) => m.node.classList.add('yay'));
      setTimeout(() => {
        if (hero.node.dataset.pose === 'yay') pose(working ? 'work' : 'idle');
        all.forEach((m) => m.node.classList.remove('yay'));
      }, 2600);
    },
    cheer() {
      crew.forEach((m) => m.node.classList.add('yay'));
      setTimeout(() => crew.forEach((m) => m.node.classList.remove('yay')), 1400);
    },
    work(on) {
      working = on;
      wake();
      if (on) {
        stop(hero);
        pose('work');
        say(hero, 'Building…', 1800);
      } else if (hero.node.dataset.pose === 'work') pose('idle');
    },
    wake() {
      lastInput = 0;
      asleep = true;
      wake(true);
      crew.forEach((m) => say(m, 'Morning!', 1600));
    },
  };
}
