// The Monos on the desktop floor. The Hero Mono idles, waves when pointed at, walks, falls asleep when nobody does
// anything for a while, works on its laptop while the terminal builds and celebrates events. The crew strolls about.
// Clicking any Mono opens the chat window. With reduced motion nobody walks or hops; poses still change.
import { $$, el } from './dom.js';

const SLEEP_AFTER = 30_000;

export function initMonos({ reduced, phone, onChat }) {
  const floor = document.querySelector('.floor');
  const all = $$('.mono', floor).map((node, i) => ({
    node,
    hero: node.classList.contains('hero'),
    name: node.dataset.mono,
    x: 0,
    target: null,
    speed: node.classList.contains('hero') ? 70 : 38 + i * 7,
    wait: 1500 + i * 900,
    busy: 0,
  }));
  const hero = all.find((m) => m.hero);
  let last = performance.now();
  let lastInput = Date.now();
  let asleep = false;
  let working = false;
  let raf = 0;

  const width = () => floor.clientWidth;
  const size = (m) => m.node.offsetWidth || 96;
  const pose = (m, p) => m.hero && (m.node.dataset.pose = p);
  const put = (m) => m.node.style.setProperty('--mx', `${Math.round(m.x)}px`);

  function layout() {
    const w = width();
    all.forEach((m, i) => {
      // The hero starts at the right (in front of the Workshop like the poster); the crew spreads over the rest.
      m.x = m.hero ? w * (phone.matches ? 0.55 : 0.7) : Math.max(8, (w - 120) * (0.08 + 0.19 * (i - 1)));
      m.target = null;
      put(m);
    });
  }

  function say(m, text, ms = 2200) {
    m.node.querySelector('.say')?.remove();
    const b = el('span', 'say', text);
    b.setAttribute('aria-hidden', 'true');
    m.node.append(b);
    clearTimeout(m.sayT);
    m.sayT = setTimeout(() => b.remove(), ms);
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
        if (m.hero && !working) pose(m, 'idle');
        continue;
      }
      moving = true;
      m.x += Math.sign(d) * Math.min(Math.abs(d), m.speed * dt);
      m.node.classList.toggle('left', d < 0);
      if (m.hero) pose(m, Math.floor(now / 200) % 2 ? 'step' : 'stride');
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
    if (reduced.matches || asleep || m.busy > Date.now() || (m.hero && working) || m.target !== null) return;
    const w = width();
    const lo = phone.matches ? 8 : 130;
    const span = Math.max(80, w - size(m) - lo - 8);
    const step = (Math.random() * 0.4 + 0.1) * span * (Math.random() < 0.5 ? -1 : 1);
    m.target = Math.max(lo, Math.min(lo + span, m.x + step));
    m.node.classList.add('walking');
    loop();
  }

  function stop(m) {
    m.target = null;
    m.node.classList.remove('walking');
  }

  // A slow heartbeat: each Mono decides now and then whether to walk; the hero falls asleep when nobody is around.
  setInterval(() => {
    if (!asleep && Date.now() - lastInput > SLEEP_AFTER && !working) {
      asleep = true;
      all.forEach(stop);
      pose(hero, 'sleep');
      hero.node.setAttribute('aria-label', 'Hero Mono, asleep: wake it and chat');
      return;
    }
    for (const m of all) if (Math.random() < (m.hero ? 0.25 : 0.35)) stroll(m);
  }, 2500);

  function wake(greet = false) {
    lastInput = Date.now();
    if (!asleep) return;
    asleep = false;
    hero.node.setAttribute('aria-label', 'Hero Mono: say hi and chat');
    pose(hero, 'wave');
    if (greet) say(hero, "I'm up! I'm up!");
    hero.busy = Date.now() + 1500;
    setTimeout(() => hero.node.dataset.pose === 'wave' && pose(hero, 'idle'), 1500);
  }
  for (const ev of ['pointermove', 'keydown', 'pointerdown', 'scroll', 'wheel']) addEventListener(ev, () => wake(), { passive: true });

  for (const m of all) {
    const hi = () => {
      wake();
      if (m.hero) {
        stop(m);
        if (!working) pose(m, 'wave');
        say(m, 'Hi! Click to chat.');
      } else {
        stop(m);
        say(m, `Hi, I'm ${m.name}!`);
      }
      m.busy = Date.now() + 2500;
    };
    const bye = () => m.hero && m.node.dataset.pose === 'wave' && pose(m, 'idle');
    m.node.addEventListener('pointerenter', hi);
    m.node.addEventListener('focus', hi);
    m.node.addEventListener('pointerleave', bye);
    m.node.addEventListener('blur', bye);
    m.node.addEventListener('click', () => onChat(m.name));
  }

  layout();
  addEventListener('resize', () => all.forEach((m) => (m.x = Math.min(m.x, width() - size(m) - 8), put(m))));
  phone.addEventListener('change', layout);

  return {
    celebrate(text) {
      wake();
      stop(hero);
      pose(hero, 'yay');
      say(hero, text, 2400);
      hero.busy = Date.now() + 2600;
      all.forEach((m) => !m.hero && m.node.classList.add('yay'));
      setTimeout(() => {
        if (hero.node.dataset.pose === 'yay') pose(hero, working ? 'work' : 'idle');
        all.forEach((m) => m.node.classList.remove('yay'));
      }, 2400);
    },
    cheer() {
      all.forEach((m) => !m.hero && m.node.classList.add('yay'));
      setTimeout(() => all.forEach((m) => m.node.classList.remove('yay')), 1300);
    },
    work(on) {
      working = on;
      wake();
      if (on) {
        stop(hero);
        pose(hero, 'work');
        say(hero, 'Building...', 1800);
      } else if (hero.node.dataset.pose === 'work') pose(hero, 'idle');
    },
    wake() {
      lastInput = 0;
      asleep = true;
      wake(true);
      all.forEach((m) => !m.hero && say(m, 'Morning!', 1600));
    },
  };
}
