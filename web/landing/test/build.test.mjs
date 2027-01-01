// Checks of the landing build output and sources: CSP-safe (no inline code, no HTML string sinks), self-hosted,
// correct links per target, noindex on beta. Run with `pnpm test:scripts` (node --test).
import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, readFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { after, before, describe, it } from 'node:test';
import { fileURLToPath } from 'node:url';
import { build, starsWanted } from '../build.mjs';
import { ROUTES, fmtStars, renderPage } from '../src/html/page.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const src = path.join(here, '..', 'src');
const dirs = [];
const out = {};

before(async () => {
  for (const target of ['prod', 'beta']) {
    const dir = mkdtempSync(path.join(tmpdir(), `landing-${target}-`));
    dirs.push(dir);
    // A fixed star count: the tests never call GitHub.
    await build({ target, out: dir, stars: 1234 });
    out[target] = dir;
  }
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
    assert.ok(existsSync(path.join(out.prod, 'landing', 'og.jpg')));
    assert.ok(existsSync(path.join(out.prod, 'landing', 'og.png')));
  });
});

describe('web font and GitHub stars', () => {
  it('self-hosts the OFL font with its licence, preloads it and declares it in os.css', () => {
    const font = path.join(out.prod, 'landing', 'fonts', 'nunito-latin.woff2');
    assert.ok(existsSync(font));
    assert.ok(readFileSync(font).length < 60_000, 'the subset stays small');
    assert.match(readFileSync(path.join(out.prod, 'landing', 'fonts', 'OFL.txt'), 'utf8'), /SIL Open Font License/);
    assert.match(page('prod'), /<link rel="preload" href="\/landing\/fonts\/nunito-latin\.woff2" as="font" type="font\/woff2" crossorigin>/);
    const css = readFileSync(path.join(out.prod, 'landing', 'os.css'), 'utf8');
    assert.match(css, /@font-face \{ font-family: "Nunito"; src: url\("\/landing\/fonts\/nunito-latin\.woff2"\)/);
    assert.doesNotMatch(css + page('prod'), /fonts\.googleapis|fonts\.gstatic/, 'no third-party font host');
  });
  it('shows the star count read at build time, and no number without one', () => {
    assert.match(page('prod'), /Star · <b class="st-n" title="1,234 stars on GitHub">1\.2k<\/b>/);
    assert.doesNotMatch(page('prod'), /api\.github\.com/, 'the page never calls GitHub');
    assert.match(renderPage('prod', 'https://zptah.app', '/', { stars: null }), />Star on GitHub<\/a>/);
    assert.deepEqual([0, 987, 1000, 1234, 9950, 12345].map(fmtStars), ['0', '987', '1k', '1.2k', '9.9k', '12k']);
  });
});

describe('window pages on the production site', () => {
  const windowRoutes = ROUTES.filter((r) => r !== '/');
  it('prod writes landing/<route>/index.html with that window open, and canonical to its own URL', () => {
    for (const route of windowRoutes) {
      const html = readFileSync(path.join(out.prod, 'landing', route, 'index.html'), 'utf8');
      assert.match(html, new RegExp(`<meta name="zptah-window" content="${route.replaceAll('/', '')}">`), route);
      assert.match(html, new RegExp(`<link rel="canonical" href="https://zptah\\.app${route}">`), route);
    }
  });
  it('the sitemap lists the Workshop, every window page and the privacy policy', () => {
    const xml = readFileSync(path.join(out.prod, 'sitemap.xml'), 'utf8');
    const locs = [...xml.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1]);
    assert.deepEqual(locs, [...ROUTES, '/privacy'].map((r) => `https://zptah.app${r}`));
  });
  it('the Worker routes exactly these windows (worker/src/landingRoutes.ts LANDING_WINDOW_ROUTES)', () => {
    const ts = readFileSync(path.join(here, '..', '..', 'worker', 'src', 'landingRoutes.ts'), 'utf8');
    const list = [...ts.match(/LANDING_WINDOW_ROUTES = \[([^\]]*)\]/)[1].matchAll(/"([a-z-]+)"/g)].map((m) => m[1]);
    assert.deepEqual([...list].sort(), windowRoutes.map((r) => r.replaceAll('/', '')).sort());
  });
});

describe('zptah OS page', () => {
  it('has the menu bar, desktop icons, a dock and a window per route, with the route open', () => {
    const html = page('prod');
    for (const label of ['Product', 'Docs', 'Pricing', 'Changelog', 'More']) assert.match(html, new RegExp(`>${label}</`));
    for (const [id, p] of [['product', '/product/'], ['docs', '/docs/'], ['pricing', '/download/'], ['changelog', '/changelog/'], ['terminal', '/terminal/'], ['trash', '/trash/']]) assert.match(html, new RegExp(`class="dicon" href="${p}" data-open="${id}"`));
    assert.match(html, /<nav class="dock" aria-label="Dock">/);
    for (const route of ROUTES) assert.match(html, new RegExp(`data-path="${route.replace(/\//g, '\\/')}"`));
    assert.match(html, /id="win-home"[^>]*role="dialog"[^>]*>/);
    assert.doesNotMatch(html.match(/<section class="win" id="win-home"[^>]*>/)[0], / hidden/);
    assert.match(html.match(/<section class="win dark" id="win-terminal"[^>]*>/)[0], / hidden/);
    const term = renderPage('prod', 'https://zptah.app', '/terminal/');
    assert.doesNotMatch(term.match(/<section class="win dark" id="win-terminal"[^>]*>/)[0], / hidden/);
    assert.match(term, /<title>Terminal - zptah<\/title>/);
    assert.match(term, /<link rel="canonical" href="https:\/\/zptah\.app\/terminal\/">/);
    assert.match(html, /Download for Mac/);
  });
  it('beta writes a page per route; the app demos are in the page, with no frame', () => {
    for (const route of ROUTES.filter((r) => r !== '/')) assert.ok(existsSync(path.join(out.beta, route, 'index.html')), route);
    const html = renderPage('beta');
    assert.doesNotMatch(html, /<iframe|\/demo\//);
    assert.match(html, /<div class="za" data-za>/);
    assert.doesNotMatch(html, /data-ios|iPhone/, 'the unreleased iPhone app is not shown');
    for (const label of ['Read-only', 'Supervised', 'Auto-accept edits', 'Auto', 'Full access', 'Allow once', 'Sign in with passkey']) assert.ok(html.includes(label) || readFileSync(path.join(here, '..', 'src', 'js', 'demo.js'), 'utf8').includes(label), label);
  });
  it('ships every image it references, as WebP, with sizes and lazy loading below the fold', () => {
    const html = page('prod');
    for (const m of html.matchAll(/src="\/landing\/(v3\/[^"]+)"/g)) assert.ok(existsSync(path.join(out.prod, 'landing', m[1])), m[1]);
    for (const m of html.matchAll(/<img [^>]*>/g)) assert.match(m[0], /width="\d+" height="\d+"/, m[0]);
    assert.ok((html.match(/loading="lazy"/g) ?? []).length > 20);
    const css = readFileSync(path.join(out.prod, 'landing', 'os.css'), 'utf8');
    assert.match(css, /@media \(prefers-reduced-motion: reduce\)/);
    assert.match(css, /@media \(max-width: 759px\)/);
  });
  it('every Mono on the desktop is a button with a name', () => {
    const monos = page('prod').match(/<button class="mono (hero|crew)[^>]*>/g) ?? [];
    assert.equal(monos.length, 6);
    for (const m of monos) assert.match(m, /aria-label="[^"]+"/);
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
      /off until you agree/,
      /DO_NOT_TRACK=1/,
      /Never: message text, prompts, file names or paths/,
      /PostHog/,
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

describe('the contract of the landing (sign-up, boot, motion, the companion story)', () => {
  it('puts Get started (/register) and the web app sign-in on the page, and Get started in the hero', () => {
    const html = page('prod');
    const hero = html.slice(html.indexOf('<section class="hero">'), html.indexOf('</section>', html.indexOf('<section class="hero">')));
    assert.match(hero, /<a class="btn lg" href="\/register">Get started<\/a>/);
    assert.match(html, /<a class="btn" href="\/register">Get started<\/a> <a class="btn ghost" href="\/login">Sign in<\/a>/);
  });
  it('the boot script marks the page as scripted and sends an installed app at / to /app', () => {
    const boot = readFileSync(path.join(out.prod, 'landing', 'js', 'boot.js'), 'utf8');
    assert.match(boot, /classList\.add\('js'\)/);
    assert.match(boot, /location\.replace\('\/app'\)/);
  });
  it('has a reduced-motion rule', () => {
    assert.match(readFileSync(path.join(out.prod, 'landing', 'os.css'), 'utf8'), /@media \(prefers-reduced-motion: ?reduce\)/);
  });
  it('tells the web companion story: end-to-end encrypted, passkey sign-in', () => {
    const html = page('prod');
    assert.match(html, /end-to-end encrypted/i);
    assert.match(html, /passkey/i);
  });
});

describe('review fixes: links, copy, network, iPhone', () => {
  it('links no upstream repository and no MonoCode branding (scripts/check-web-isolation.mjs)', () => {
    for (const route of ROUTES) {
      const html = renderPage('prod', 'https://zptah.app', route);
      assert.doesNotMatch(html, /hardbeat920|MonoCode/i, route);
    }
  });
  it('downloads link the releases page, never releases/latest (native releases are never "latest")', () => {
    const html = page('prod') + renderPage('prod', 'https://zptah.app', '/download/');
    assert.match(html, /href="https:\/\/github\.com\/hhoangg\/zptah\/releases"/);
    assert.doesNotMatch(html, /releases\/latest/);
  });
  it('describes the macOS signing as it is', () => {
    const html = renderPage('prod', 'https://zptah.app', '/download/');
    assert.match(html, /signed with a stable self-signed certificate, not notarized/);
    assert.doesNotMatch(html, /ad-hoc/);
  });
  it('hardcodes no release version or release notes: the changelog window links GitHub Releases', () => {
    const html = renderPage('prod', 'https://zptah.app', '/changelog/');
    assert.match(html, /Read the release notes on GitHub/);
    assert.doesNotMatch(html, /zptah \d+\.\d+\.\d+/);
  });
  it('asks GitHub for stars only on an opt-in build outside CI', () => {
    assert.equal(starsWanted({}), false);
    assert.equal(starsWanted({ ZPTAH_LANDING_STARS: '1' }), true);
    assert.equal(starsWanted({ ZPTAH_LANDING_STARS: '1', CI: 'true' }), false);
    assert.equal(starsWanted({ CI: 'true' }), false);
  });
  it('does not show the unreleased iPhone app anywhere (SHOW_IPHONE off), nor an Apple logo', () => {
    assert.ok(!ROUTES.includes('/iphone/'));
    for (const route of ROUTES) {
      const html = renderPage('prod', 'https://zptah.app', route);
      assert.doesNotMatch(html, /iPhone|data-ios|icon-phone|coming soon/i, route);
      assert.doesNotMatch(html, /M16\.4 12\.6c0-2\.6/, `${route}: the Apple logo path`);
    }
    assert.match(page('prod'), /<svg[^>]*><path d="M12 4v11m-5-5l5 5 5-5M5 20h14"\/><\/svg>Download for Mac/);
  });
});
