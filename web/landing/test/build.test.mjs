// Checks of the landing build output and sources: CSP-safe (no inline code, no HTML string sinks), self-hosted,
// correct links per target, noindex on beta. Run with `pnpm test:scripts` (node --test).
import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, readFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { after, before, describe, it } from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from '../build.mjs';
import { PROV } from '../src/data.mjs';
import { detectOs } from '../src/js/extras.js';
import { fetchStars, formatStars } from '../src/stars.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const src = path.join(here, '..', 'src');
const dirs = [];
const out = {};

before(async () => {
  for (const target of ['prod', 'beta']) {
    const dir = mkdtempSync(path.join(tmpdir(), `landing-${target}-`));
    dirs.push(dir);
    await build({ target, out: dir, stars: 1234 });
    out[target] = dir;
  }
  // The same page without a star count (GitHub unreachable at build time).
  const dir = mkdtempSync(path.join(tmpdir(), 'landing-nostars-'));
  dirs.push(dir);
  await build({ target: 'prod', out: dir, stars: null });
  out.nostars = dir;
});
after(() => dirs.forEach((d) => rmSync(d, { recursive: true, force: true })));

const page = (target) => readFileSync(path.join(out[target], 'landing', 'index.html'), 'utf8');
function walk(dir) {
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile())
    .map((e) => path.join(e.parentPath, e.name));
}

describe('page under the production CSP', () => {
  for (const target of ['prod', 'beta']) {
    it(`${target}: no inline script or style element, no inline event handler`, () => {
      const html = page(target);
      for (const m of html.matchAll(/<script\b([^>]*)>/g)) {
        assert.ok(/\bsrc="/.test(m[1]) || /type="application\/json"/.test(m[1]), `inline script: ${m[0]}`);
      }
      assert.doesNotMatch(html, /<style[\s>]/);
      assert.doesNotMatch(html, /\son[a-z]+="/i);
    });

    it(`${target}: loads nothing from another origin`, () => {
      const html = page(target);
      for (const m of html.matchAll(/\s(?:src|href)="(https?:)?\/\/[^"]+"/g)) {
        // Links the reader can follow are fine; resources are not.
        const tag = html.slice(html.lastIndexOf('<', m.index), m.index + m[0].length);
        assert.ok(/^<a\s/.test(tag) || /rel="canonical"/.test(tag), `external resource: ${tag}`);
      }
      assert.doesNotMatch(page(target) + readFileSync(path.join(out[target], 'landing', 'landing.css'), 'utf8'), /url\(\s*["']?https?:|@import|fonts\.(googleapis|gstatic)/);
    });
  }

  it('the scripts never assign a string to an HTML sink (Trusted Types)', () => {
    for (const file of walk(path.join(src, 'js'))) {
      const text = readFileSync(file, 'utf8').replace(/^\s*\/\/.*$/gm, '');
      assert.doesNotMatch(text, /\.(innerHTML|outerHTML)\s*=|insertAdjacentHTML|document\.write|\beval\(|new Function|createContextualFragment|DOMParser/, file);
    }
  });
});

describe('targets', () => {
  it('prod: relative app links, canonical, no noindex', () => {
    const html = page('prod');
    assert.match(html, /href="\/login"/);
    assert.match(html, /href="\/register"/);
    assert.doesNotMatch(html, /https:\/\/zptah\.app\/(login|register)/);
    assert.match(html, /<link rel="canonical" href="https:\/\/zptah\.app\/">/);
    assert.doesNotMatch(html, /noindex/);
    assert.match(html, /<meta name="zptah-page" content="landing">/);
    assert.ok(!existsSync(path.join(out.prod, 'index.html')), 'prod writes landing/, robots.txt and sitemap.xml only');
    assert.match(readFileSync(path.join(out.prod, 'sitemap.xml'), 'utf8'), /<loc>https:\/\/zptah\.app\/<\/loc>/);
    const robots = readFileSync(path.join(out.prod, 'robots.txt'), 'utf8');
    assert.match(robots, /^Disallow: \/app\$$/m);
    assert.match(robots, /^Disallow: \/pair$/m);
    assert.doesNotMatch(robots, /^Disallow: \/app$/m, 'a prefix rule would block /apple-touch-icon.png');
    assert.doesNotMatch(robots, /__SITE__/);
  });

  it('beta: absolute app links, noindex meta, site-root files, noindex header, production CSP', () => {
    const html = page('beta');
    assert.match(html, /href="https:\/\/zptah\.app\/login"/);
    assert.match(html, /href="https:\/\/zptah\.app\/register"/);
    assert.doesNotMatch(html, /href="\/(login|register)"/);
    assert.match(html, /<meta name="robots" content="noindex, nofollow">/);
    assert.doesNotMatch(html, /rel="canonical"/);
    assert.equal(readFileSync(path.join(out.beta, 'index.html'), 'utf8'), html);
    assert.equal(readFileSync(path.join(out.beta, 'robots.txt'), 'utf8'), 'User-agent: *\nDisallow: /\n');
    const headers = readFileSync(path.join(out.beta, '_headers'), 'utf8');
    assert.match(headers, /X-Robots-Tag: noindex, nofollow/);
    assert.match(headers, /require-trusted-types-for 'script'/);
    assert.match(headers, /script-src 'self'; style-src 'self'/);
    for (const f of ['favicon.ico', 'favicon.svg', 'apple-touch-icon.png']) assert.ok(existsSync(path.join(out.beta, f)), f);
  });

  it('has OG and Twitter meta with an image that exists', () => {
    const html = page('prod');
    for (const name of ['og:title', 'og:description', 'og:image', 'og:url', 'twitter:card', 'twitter:image']) assert.ok(html.includes(`"${name}"`), name);
    assert.ok(existsSync(path.join(out.prod, 'landing', 'og.png')));
  });

  it('uses the Hugeicons the web app uses for the phone', () => {
    assert.match(page('prod'), /<symbol id="i-hg-sidebar-right"/);
    assert.match(page('prod'), /<symbol id="i-hg-mic"/);
  });
});

describe('remote control, reveal and hero layout', () => {
  const css = () => readFileSync(path.join(out.prod, 'landing', 'landing.css'), 'utf8');
  it('has the remote-anywhere feature row', () => {
    const html = page('prod');
    assert.match(html, /<article class="frow2[^"]*" id="remote">/);
    assert.match(html, /same LAN or Wi-Fi/);
    assert.match(html, /no VPN or port forwarding/);
    assert.match(html, /passkey/);
    assert.match(html, /end-to-end encrypted/);
    assert.match(html, /class="mock any"/);
    assert.match(html, /Control your desktop agents from your phone or any browser over the internet/);
    assert.doesNotMatch(html, /remote-line/, 'the hero no longer carries the remote line');
  });
  it('marks reveal targets and ships the reveal script', () => {
    const html = page('prod');
    assert.match(html, /<h2 class="reveal">/);
    assert.ok((html.match(/class="frow2 reveal-grp/g) ?? []).length >= 6);
    assert.ok(existsSync(path.join(out.prod, 'landing', 'js', 'reveal.js')));
    assert.match(readFileSync(path.join(out.prod, 'landing', 'js', 'main.js'), 'utf8'), /initReveal\(\)/);
    assert.match(readFileSync(path.join(out.prod, 'landing', 'js', 'boot.js'), 'utf8'), /reveal-on/);
    const boot = readFileSync(path.join(out.prod, 'landing', 'js', 'boot.js'), 'utf8');
    assert.match(boot, /classList\.add\('js'\)/);
    assert.match(boot, /location\.replace\('\/app'\)/);
  });
  it('hides content only under .reveal-on and has a reduced-motion rule', () => {
    const c = css();
    assert.match(c, /\.reveal-on \.reveal[^{]*\{opacity:0/);
    assert.doesNotMatch(c.replace(/\.reveal-on[^{]*\{[^}]*\}/g, ''), /\.reveal[^{]*\{[^}]*opacity:0/);
    assert.match(c, /@media\(prefers-reduced-motion:reduce\)\{\s*\.reveal-on \.reveal[^}]*opacity:1!important[^}]*transition:none!important/);
  });
  it('puts the slim brew command after the buttons in the hero, still copyable', () => {
    const html = page('prod');
    const cta = html.slice(html.indexOf('<div class="cta">'), html.indexOf('<div class="wrap wide">'));
    assert.ok(cta.indexOf('class="cta-btns"') < cta.indexOf('class="brew'));
    assert.ok(cta.indexOf('Open web app') < cta.indexOf('class="brew'));
    assert.match(cta, /class="brew slim"><code>\$ brew install --cask hhoangg\/zptah\/zptah<\/code><button class="copy" data-copy="brew install --cask hhoangg\/zptah\/zptah"/);
    assert.match(cta, /Open source &middot; MIT &middot; does not sell tokens/);
    assert.match(css(), /\.cta\{display:flex;flex-direction:column;align-items:center/);
  });
});

describe('privacy page (Ardia design, section 11)', () => {
  const privacy = (target) => readFileSync(path.join(out[target], 'landing', 'privacy', 'index.html'), 'utf8');

  it('is built for both targets, CSP-safe and self-contained', () => {
    for (const target of ['prod', 'beta']) {
      const html = privacy(target);
      assert.doesNotMatch(html, /<script|<style[\s>]|\son[a-z]+="/i);
      assert.match(html, /<meta name="zptah-page" content="privacy">/);
      assert.match(html, /href="\/landing\/landing\.css"/);
      for (const m of html.matchAll(/\s(?:src|href)="(https?:)?\/\/[^"]+"/g)) {
        const tag = html.slice(html.lastIndexOf('<', m.index), m.index + m[0].length);
        assert.ok(/^<a\s/.test(tag) || /rel="canonical"/.test(tag), `external resource: ${tag}`);
      }
    }
  });

  it('discloses what the Ardia design requires', () => {
    const html = privacy('prod');
    for (const re of [
      /run[s]? the <code>ardia<\/code> command/,
      /content of the pages a Mono reads/,
      /titles and addresses of its tabs/,
      /No zptah server is involved in browsing/,
      /AI provider you configured/,
      /No analytics, no telemetry and no crash reports/,
      /No sale and no transfer/,
      /No advertising/,
      /creditworthiness or for lending/,
      /audit log/,
      /Control is Ardia's own model/,
      /any local program on your computer can drive Ardia/,
      /private folder on your computer/,
      /zptah's own calls to the local <code>ardia<\/code> command/,
      /saving the steps of a session as a flow/,
      /does not ask you first/,
      /browser output folder on your computer/,
      /conversation transcript on your computer/,
      /neither is airtight/,
      /caught after it happens/,
      /Contact and change log/,
    ]) assert.match(html, re);
    assert.doesNotMatch(html, /cannot reach Ardia except/);
    for (const re of [/native messaging/i, /extension storage/i, /debugger/i, /Chrome Web Store/i, /Limited Use/]) {
      assert.doesNotMatch(html, re);
    }
  });

  it('prod: canonical, in the sitemap, linked from the footer; beta: noindex and absolute link', () => {
    assert.match(privacy('prod'), /<link rel="canonical" href="https:\/\/zptah\.app\/privacy">/);
    assert.doesNotMatch(privacy('prod'), /noindex/);
    assert.match(readFileSync(path.join(out.prod, 'sitemap.xml'), 'utf8'), /<loc>https:\/\/zptah\.app\/privacy<\/loc>/);
    assert.match(page('prod'), /<a href="\/privacy">Privacy<\/a>/);
    assert.match(page('beta'), /<a href="https:\/\/zptah\.app\/privacy">Privacy<\/a>/);
    assert.match(privacy('beta'), /<meta name="robots" content="noindex, nofollow">/);
    assert.equal(readFileSync(path.join(out.beta, 'privacy', 'index.html'), 'utf8'), privacy('beta'));
    assert.ok(!existsSync(path.join(out.prod, 'privacy')), 'prod keeps everything under landing/');
  });
});

describe('landing refresh', () => {
  const css = () => readFileSync(path.join(out.prod, 'landing', 'landing.css'), 'utf8');
  const index = (html, needle) => {
    const i = html.indexOf(needle);
    assert.ok(i >= 0, `missing ${needle}`);
    return i;
  };

  it('formats star counts like 1.2k', () => {
    assert.equal(formatStars(0), '0');
    assert.equal(formatStars(999), '999');
    assert.equal(formatStars(1000), '1k');
    assert.equal(formatStars(1234), '1.2k');
    assert.equal(formatStars(15990), '15.9k');
    assert.equal(formatStars(null), '');
    assert.equal(formatStars(undefined), '');
  });

  it('fetchStars never throws and returns null on any failure', async () => {
    assert.equal(await fetchStars({ fetchImpl: async () => { throw new Error('offline'); } }), null);
    assert.equal(await fetchStars({ fetchImpl: async () => ({ ok: false }) }), null);
    assert.equal(await fetchStars({ fetchImpl: async () => ({ ok: true, json: async () => ({}) }) }), null);
    assert.equal(await fetchStars({ fetchImpl: async () => ({ ok: true, json: async () => ({ stargazers_count: 42 }) }) }), 42);
  });

  it('draws the GitHub button with the star count, or without a number', () => {
    assert.match(page('prod'), /<a class="gh" href="https:\/\/github\.com\/hhoangg\/zptah" aria-label="GitHub, 1\.2k stars">[\s\S]*?<span class="gh-n">1\.2k<\/span><\/a>/);
    const none = readFileSync(path.join(out.nostars, 'landing', 'index.html'), 'utf8');
    assert.match(none, /<a class="gh" href="https:\/\/github\.com\/hhoangg\/zptah">[\s\S]*?GitHub<\/a>/);
    assert.doesNotMatch(none, /gh-n|stars"/);
  });

  it('puts Monos in the hero and as the first feature section', () => {
    const html = page('prod');
    assert.match(html, /<p class="sub">[\s\S]*?Monos remember, keep habits, start sessions and run workflows for you\.<\/p>/);
    assert.match(html, /<h1>Every coding agent\. One window\.<span class="h1b"> Monos to run them\.<\/span><\/h1>/);
    const first = html.match(/<article class="frow2[^"]*"[^>]*>[\s\S]*?<\/article>/)[0];
    assert.match(first, /id="monos"/);
    assert.match(first, /<span class="kick">Monos<\/span>/);
    assert.match(first, /Chief/);
    assert.ok(index(html, 'id="monos"') < index(html, 'id="remote"'));
  });

  it('names and marks the providers inline in the hero subheadline, with the count from PROV', () => {
    const html = page('prod');
    const sub = html.match(/<p class="sub">([\s\S]*?)<\/p>/)[1];
    for (const [id, name] of [['claude', 'Claude Code'], ['codex', 'Codex'], ['cursor', 'Cursor'], ['grok', 'Grok Build']]) {
      assert.ok(sub.includes(`<span class="hp"><svg class="pm`) && sub.includes(`href="#i-${id}"/></svg><b>${name}</b></span>`), name);
    }
    assert.match(sub, new RegExp(`and ${PROV.length - 4} more as tabs and splits`));
    assert.doesNotMatch(html, /hprov/);
  });

  it('has the platforms pill with real builds only', () => {
    const html = page('prod');
    assert.match(html, /<p class="plat">Available on <b>macOS<\/b> &middot; <b>Windows<\/b> &middot; <b>Linux<\/b> &middot; <b>Web\/PWA<\/b><\/p>/);
    assert.ok(html.indexOf('class="plat"') < html.indexOf('<h1>'), 'the pill sits above the h1');
  });

  it('renders a download button that works without scripts and a hidden menu of builds', () => {
    const html = page('prod');
    assert.match(html, /<a class="btn pri dl-main" id="dl-main" href="#install">[\s\S]*?<span id="dl-label">Download for macOS<\/span><\/a>/);
    assert.match(html, /<button class="btn pri dl-tg" id="dl-tg" type="button" aria-expanded="false" aria-controls="dl-menu" aria-label="Other downloads">/);
    const menu = html.match(/<div class="dl-menu" id="dl-menu" hidden>([\s\S]*?)<\/div><\/div>/)[1];
    for (const os of ['mac', 'win', 'linux']) assert.ok(menu.includes(`data-os="${os}"`), os);
    for (const file of ['zptah.zip', 'zptah-setup.exe', 'zptah.AppImage', 'zptah.deb', 'zptah.rpm']) assert.ok(menu.includes(`<b>${file}</b>`), file);
    assert.match(menu, /href="https:\/\/github\.com\/hhoangg\/zptah\/releases"/);
    assert.match(menu, /brew install --cask hhoangg\/zptah\/zptah/);
    assert.match(css(), /\.dl-tg\{display:none/, 'the toggle is hidden without scripts');
    assert.match(css(), /\.js \.dl-tg\{display:inline-flex\}/);
  });

  it('wires the download menu without HTML sinks (Escape, outside click, aria-expanded)', () => {
    const js = readFileSync(path.join(out.prod, 'landing', 'js', 'extras.js'), 'utf8');
    assert.match(js, /aria-expanded/);
    assert.match(js, /e\.key !== 'Escape'/);
    assert.match(js, /root\.contains\(e\.target\)/);
    assert.match(readFileSync(path.join(out.prod, 'landing', 'js', 'main.js'), 'utf8'), /initDownload\(\)/);
  });

  it('detects the OS of the visitor', () => {
    assert.equal(detectOs('macOS'), 'mac');
    assert.equal(detectOs('MacIntel Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)'), 'mac');
    assert.equal(detectOs('Windows'), 'win');
    assert.equal(detectOs('Win32 Mozilla/5.0 (Windows NT 10.0; Win64; x64)'), 'win');
    assert.equal(detectOs('Linux x86_64 Mozilla/5.0 (X11; Linux x86_64)'), 'linux');
    assert.equal(detectOs('Linux armv8l Mozilla/5.0 (Linux; Android 14)'), null);
    assert.equal(detectOs('iPhone Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)'), null);
    assert.equal(detectOs(''), null);
    assert.equal(detectOs(undefined), null);
  });

  it('has the FAQ with details/summary, a nav link and no JS needed', () => {
    const html = page('prod');
    assert.match(html, /<a href="#faq">FAQ<\/a>/);
    const faq = html.match(/<section class="sec alt" id="faq">([\s\S]*?)<\/section>/)[1];
    assert.equal((faq.match(/<details class="qa">/g) ?? []).length, 5);
    for (const q of ['Is zptah free?', 'Where does my data live?', 'Which agents does it support?', 'Is it safe to let agents work on my machine?', 'Which operating systems does it run on?']) {
      assert.ok(faq.includes(`<summary>${q}`), q);
    }
    assert.match(faq, /MIT/);
    assert.match(faq, /end-to-end encrypted/);
    assert.match(faq, /passkey/);
    assert.match(faq, /Read-only, Supervised \(the default\), Auto-accept edits, Auto or Full access/);
    assert.match(faq, /cannot switch a coding session to Full access/);
    assert.ok(index(html, 'id="install"') < index(html, 'id="faq"'));
    assert.ok(index(html, 'id="faq"') < index(html, '<footer'));
  });

  it('has no hero light effect (removed by the owner): no beam pseudo-elements and no light keyframes', () => {
    const c = css();
    assert.doesNotMatch(c, /Hero light|@keyframes lite-/);
    assert.doesNotMatch(c, /\.stage::(?:before|after)|\.dcol::(?:before|after)|\.dwrap::after|\.phone::(?:before|after)/);
  });

  it('shows the desktop alone and overlays the phone on step 5 (no layout shift, below the cursor layer)', () => {
    const html = page('prod');
    assert.match(html, /<div class="stage" id="stage" data-focus="desktop">/);
    assert.doesNotMatch(html, /id="stage"[^>]*data-phone/, 'the phone is hidden until the demo reaches step 5');
    const c = css();
    assert.match(c, /\.stage\{position:relative;margin:44px auto 0;max-width:1100px\}/, 'one centered column, no grid');
    assert.doesNotMatch(c, /\.stage\{[^}]*grid-template-columns:minmax\(0,1fr\) 300px/);
    const ov = c.slice(c.indexOf('@media(min-width:700px){'));
    assert.match(ov, /\.pcol\{position:absolute;[^}]*z-index:25;[^}]*opacity:0;visibility:hidden;transform:translateY\(40px\)/);
    assert.match(ov, /\.stage\[data-phone=on\] \.pcol\{opacity:1;visibility:visible;transform:none/);
    assert.match(ov, /prefers-reduced-motion:reduce\)\{\s*\.pcol,\.stage\.nomo \.pcol\{transform:none/, 'reduced motion: fade only');
    assert.match(ov, /\.stage\.nomo \.pcol,\.stage\.nomo\[data-phone=on\] \.pcol\{transition:none!important\}/, 'a restart hides the phone at once');
    assert.match(ov, /\.stage\[data-phone=on\] \.col,[^{]*\.cwrap\{margin:0 auto 0 0;max-width:min\(832px,calc\(100% - 71px/, 'the chat column keeps left of the phone so the approval card stays visible');
    assert.match(c, /\.curlayer\{[^}]*z-index:30/);
    const demo = readFileSync(path.join(here, '..', 'src', 'js', 'demo.js'), 'utf8');
    assert.match(demo, /stage\.dataset\.phone = 'on'/);
    assert.match(demo, /stage\.removeAttribute\('data-phone'\)/);
  });

  it('centers the caption and the Pause button on one line', () => {
    const c = css();
    assert.match(c, /\.capr\{display:flex;align-items:center;[^}]*min-height:46px\}/);
    assert.doesNotMatch(c, /\.cap\{[^}]*min-height/, 'the caption has no min-height that pushes its text above the button');
  });
});

// En dash and em dash, built from code points so this file does not contain them.
const DASHES = new RegExp('[' + String.fromCharCode(0x2013, 0x2014) + ']');

describe('sources', () => {
  it('contain no em or en dash', () => {
    const root = path.join(here, '..');
    for (const file of walk(root).filter((f) => !f.includes(`${path.sep}dist`) && /\.(mjs|js|css|jsonc|svg)$/.test(f))) {
      assert.doesNotMatch(readFileSync(file, 'utf8'), DASHES, file);
    }
  });
});
