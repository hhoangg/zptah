// Run after `vite build` (see the `build` script). Fails when the Worker assets directory
// (app/dist/client, the `assets.directory` of web/wrangler.jsonc) lacks `_headers` or the default
// CSP, lacks a sound sw.js, or holds a Worker bundle, a sourcemap or the dev mock API marker that would be served to the public.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const client = join(here, "..", "dist", "client");
const problems = [];

const headers = join(client, "_headers");
if (!existsSync(headers)) {
  problems.push("dist/client/_headers is missing");
} else {
  const text = readFileSync(headers, "utf8");
  if (!process.env.MONOPTAH_RP_ORIGIN && !text.includes("connect-src 'self' wss://zptah.app;")) {
    problems.push("dist/client/_headers lacks the default CSP connect-src 'self' wss://zptah.app");
  }
  if (!text.includes("Content-Security-Policy:")) problems.push("dist/client/_headers has no Content-Security-Policy");
}

// The dev mocks must never ship: their unique markers (features/accounts/mock/index.ts and
// features/settings/mockDesktopLink.ts, the mock desktop adapter) may not appear in any served file.
const MOCK_MARKERS = ["__MONOPTAH_MOCK_API__", "__MONOPTAH_MOCK_DESKTOP__"];

for (const entry of readdirSync(client, { recursive: true, withFileTypes: true })) {
  if (!entry.isFile()) continue;
  const name = entry.name;
  const dir = entry.parentPath.slice(client.length);
  if (name.endsWith(".map")) problems.push(`sourcemap in the assets directory: ${join(dir, name)}`);
  const file = join(entry.parentPath, name);
  if (/\.(js|mjs|css|html|json|map)$/.test(name)) {
    const text = readFileSync(file, "utf8");
    for (const marker of MOCK_MARKERS) {
      if (text.includes(marker)) problems.push(`mock marker ${marker} found in ${join(dir, name)}`);
    }
  }
  if (name === "wrangler.json" || name === "index.js") problems.push(`Worker bundle file in the assets directory: ${join(dir, name)}`);
}

// The service worker (W-12): it must exist, keep the navigation denylist for /api and /relay, and precache nothing under /api or /relay.
const sw = join(client, "sw.js");
if (!existsSync(sw)) {
  problems.push("dist/client/sw.js is missing");
} else {
  const text = readFileSync(sw, "utf8");
  if (!text.includes("workbox:precaching")) problems.push("sw.js does not use Workbox precaching");
  if (!text.includes("/^\\/api\\//") || !text.includes("/^\\/relay\\//")) problems.push("sw.js lacks the navigation denylist for /api and /relay");
  if (/url:\s*[`"']\/?(api|relay)\//.test(text) || /["'`]\/?(api|relay)\/[^"'`]*["'`]\s*,\s*revision/.test(text)) {
    problems.push("sw.js precaches a path under /api or /relay");
  }
}

// The landing page (web/landing, built into dist/client/landing by vite-plugins/landing.ts): the Worker
// serves it at `/` without a session cookie and at `/home`. It runs under the same CSP as the app, so it must have
// no inline script or style element and relative (production) app links.
const landingDir = join(client, "landing");
const landingIndex = join(landingDir, "index.html");
if (!existsSync(landingIndex)) {
  problems.push("dist/client/landing/index.html is missing (vite-plugins/landing.ts builds it during vite build)");
} else {
  const landing = readFileSync(landingIndex, "utf8");
  if (!landing.includes('<meta name="zptah-page" content="landing">')) problems.push("landing/index.html lacks the zptah-page meta (worker/test/landing.test.ts relies on it)");
  if (/<script(?![^>]*\ssrc=)(?![^>]*type="application\/json")[^>]*>/.test(landing)) problems.push("landing/index.html has an inline script (blocked by script-src 'self')");
  if (/<style[\s>]/.test(landing)) problems.push("landing/index.html has an inline <style> element (blocked by style-src 'self')");
  if (/noindex/.test(landing)) problems.push("landing/index.html is the beta build (noindex): build with --target prod");
  if (!landing.includes('href="/login"') || !landing.includes('href="/register"')) problems.push("landing/index.html lacks the relative /login and /register links");
  if (landing.includes("https://zptah.app/login")) problems.push("landing/index.html has absolute app links (beta target)");
  // The zptah OS bundle: its stylesheet and modules, the felt art's social card, the self-hosted font with its licence,
  // and landing.css (the privacy page).
  for (const file of ["landing.css", "os.css", "js/os.js", "js/monos.js", "js/demo.js", "js/dom.js", "js/boot.js", "app-icon.png", "og.png", "og.jpg", "fonts/nunito-latin.woff2", "fonts/OFL.txt"]) {
    if (!existsSync(join(landingDir, file))) problems.push(`dist/client/landing/${file} is missing`);
  }
  // One page per window the Worker serves (worker/src/landingRoutes.ts), each with that window open.
  const routes = readFileSync(join(here, "..", "..", "worker", "src", "landingRoutes.ts"), "utf8").match(/LANDING_WINDOW_ROUTES = \[([^\]]*)\]/);
  if (!routes?.[1]) problems.push("worker/src/landingRoutes.ts has no LANDING_WINDOW_ROUTES");
  for (const route of routes?.[1] ? [...routes[1].matchAll(/"([a-z-]+)"/g)].map((m) => m[1]) : []) {
    const page = join(landingDir, String(route), "index.html");
    if (!existsSync(page)) problems.push(`dist/client/landing/${route}/index.html is missing (the Worker serves /${route}/)`);
    else if (!readFileSync(page, "utf8").includes(`<meta name="zptah-window" content="${route}">`)) problems.push(`landing/${route}/index.html lacks its zptah-window meta`);
  }
}
for (const file of ["robots.txt", "sitemap.xml"]) {
  if (!existsSync(join(client, file))) problems.push(`dist/client/${file} is missing`);
}

// vaul and Sonner insert their CSS with a <style> element at runtime, which style-src 'self' blocks. Their stylesheets
// must be bundled into a served .css file instead (ui/drawer.tsx, ui/sonner.tsx).
const cssText = readdirSync(client, { recursive: true, withFileTypes: true })
  .filter((entry) => entry.isFile() && entry.name.endsWith(".css"))
  .map((entry) => readFileSync(join(entry.parentPath, entry.name), "utf8"))
  .join("\n");
if (!cssText.includes("data-vaul-drawer")) problems.push("the vaul stylesheet is not bundled into a served .css file");
if (!cssText.includes("data-sonner-toaster")) problems.push("the Sonner stylesheet is not bundled into a served .css file");

if (problems.length > 0) {
  console.error(problems.map((problem) => `check-dist: ${problem}`).join("\n"));
  process.exit(1);
}
console.log("check-dist: dist/client has _headers and no Worker bundle, sourcemap or mock API");
