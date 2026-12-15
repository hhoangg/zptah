// The small interactive parts outside the hero demo: provider flyout, OS chooser, copy buttons.
import { $, $$ } from './dom.js';

/** Selects a provider in a model flyout (the rail icon and its model list). */
export function pickRail(root, prov) {
  $$('.ri', root).forEach((r) => r.classList.toggle('on', r.dataset.p === prov));
  $$('.mlist', root).forEach((m) => m.classList.toggle('on', m.dataset.p === prov));
}

/** Providers section: hover or click a rail icon; it cycles by itself while in view and untouched. */
export function initProviders(reducedMotion) {
  const fly = $('#provfly');
  if (!fly) return;
  const ids = $$('.ri', fly).filter((r) => r.dataset.p).map((r) => r.dataset.p);
  let idx = 1;
  let userTouched = false;
  let visible = false;
  $$('.ri', fly).forEach((r) => {
    if (!r.dataset.p) return;
    ['mouseenter', 'click'].forEach((ev) =>
      r.addEventListener(ev, () => {
        userTouched = true;
        pickRail(fly, r.dataset.p);
      }),
    );
  });
  new IntersectionObserver(
    (entries) => {
      visible = entries[0].isIntersecting;
    },
    { threshold: 0.4 },
  ).observe(fly);
  setInterval(() => {
    if (visible && !userTouched && !document.hidden && !reducedMotion.matches) {
      pickRail(fly, ids[idx % ids.length]);
      idx++;
    }
  }, 1700);
  fly.addEventListener('mouseleave', () => {
    userTouched = false;
  });
}

/** Install section: macOS, Linux and Windows tabs, preselected from the platform. */
export function initInstall() {
  const os = $$('.os');
  const panels = $$('.opanel');
  const pick = (name) => {
    os.forEach((b) => b.classList.toggle('on', b.dataset.os === name));
    panels.forEach((p) => p.classList.toggle('on', p.dataset.os === name));
  };
  os.forEach((b) => b.addEventListener('click', () => pick(b.dataset.os)));
  const platform = (navigator.platform || '') + (navigator.userAgent || '');
  if (/Win/.test(platform)) pick('win');
  else if (/Linux/.test(platform) && !/Android/.test(platform)) pick('linux');
}

/** Copy buttons: put `data-copy` on the clipboard and say so for a moment. */
export function initCopy() {
  $$('.copy').forEach((b) => {
    b.addEventListener('click', () => {
      const label = $('span', b);
      const done = () => {
        label.textContent = 'Copied';
        setTimeout(() => {
          label.textContent = 'Copy';
        }, 1600);
      };
      if (navigator.clipboard) navigator.clipboard.writeText(b.dataset.copy).then(done, done);
      else done();
    });
  });
}

const OS_NAMES = { mac: 'macOS', win: 'Windows', linux: 'Linux' };

/** The desktop OS of a platform string (`mac`, `win`, `linux`), or null for phones, tablets and anything unknown. */
export function detectOs(platform) {
  const p = String(platform || '');
  if (/android|iphone|ipad|ipod/i.test(p)) return null;
  if (/windows|win32|win64/i.test(p)) return 'win';
  if (/mac/i.test(p)) return 'mac';
  if (/linux|x11|cros/i.test(p)) return 'linux';
  return null;
}

/**
 * Hero Download button: names the visitor's OS and links to its build, and the toggle opens a menu of the other builds.
 * The server-rendered button (macOS, link to #install) is what works without scripts; the menu stays hidden then.
 */
export function initDownload() {
  const root = $('#dl');
  if (!root) return;
  const main = $('#dl-main', root);
  const label = $('#dl-label', root);
  const toggle = $('#dl-tg', root);
  const menu = $('#dl-menu', root);
  const platform = [navigator.userAgentData?.platform, navigator.platform, navigator.userAgent].filter(Boolean).join(' ');
  const os = detectOs(platform);
  if (os) {
    label.textContent = 'Download for ' + OS_NAMES[os];
    const own = $$('.dl-row', menu).filter((r) => r.dataset.os === os);
    if (own[0]) main.setAttribute('href', own[0].getAttribute('href'));
    own.forEach((r) => {
      r.hidden = true;
    });
  }
  const setOpen = (open) => {
    menu.hidden = !open;
    toggle.setAttribute('aria-expanded', String(open));
  };
  toggle.addEventListener('click', () => setOpen(menu.hidden));
  document.addEventListener('click', (e) => {
    if (!root.contains(e.target)) setOpen(false);
  });
  root.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || menu.hidden) return;
    setOpen(false);
    toggle.focus();
  });
  root.addEventListener('focusout', (e) => {
    if (e.relatedTarget && !root.contains(e.relatedTarget)) setOpen(false);
  });
}
