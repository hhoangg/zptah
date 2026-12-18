// What the service worker may cache and answer (architecture.md 3.5, security.md). Pure data and
// predicates, no service worker globals, so a unit test can read it and check-dist can compare it with
// the built sw.js. sw.ts wires it into Workbox; vite.config.ts uses precacheShellUnderFallback for the precache manifest.
import { LANDING_ROUTES_SHARED_WITH_APP, LANDING_WINDOW_ROUTES } from "../../../worker/src/landingRoutes.ts";

/**
 * The URL the shell document is precached under, and that every navigation falls back to. Not `/index.html`: the
 * asset server answers `/index.html` with a 307 to `/` (Cloudflare `html_handling: auto-trailing-slash`), and `/` is
 * the landing page for a request without a session cookie. A worker installed on a signed-out visit to /login then
 * cached the landing page as the shell and served it for /login and every app route until a hard reload. `/app` is an
 * SPA route the asset server answers with index.html directly (`not_found_handling: single-page-application`).
 */
export const NAVIGATION_FALLBACK = "/app";

/** The build's precache entry for the shell document (relative to the worker, as vite-plugin-pwa writes it). */
const SHELL_BUILD_ENTRY = "index.html";

/** Precache the built index.html under NAVIGATION_FALLBACK instead of its file name (vite.config.ts manifestTransforms). */
export function precacheShellUnderFallback<T extends { url: string }>(entries: T[]): T[] {
  if (!entries.some((entry) => entry.url === SHELL_BUILD_ENTRY)) throw new Error(`precache manifest has no ${SHELL_BUILD_ENTRY}`);
  return entries.map((entry) => (entry.url === SHELL_BUILD_ENTRY ? { ...entry, url: NAVIGATION_FALLBACK.slice(1) } : entry));
}

/**
 * Workbox plugin for the precache: an install-time fetch that was redirected fails the install. A redirected answer is
 * a different document than the one the manifest names (the landing page, a proxy's login page), and caching it would
 * serve that document for every navigation; failing the install keeps the running worker. It must be a
 * `fetchDidSucceed` hook: by `cacheWillUpdate` Workbox's own copyRedirectedCacheableResponsesPlugin has already copied
 * the response into one with `redirected === false`. Outside install (a precache miss falling back to the network)
 * the response passes through unchanged.
 */
export const rejectRedirectedPrecache = {
  fetchDidSucceed: async ({ event, response }: { event: { type: string }; response: Response }): Promise<Response> => {
    if (event.type === "install" && response.redirected) {
      throw new Error(`precache: ${response.url || "a request"} was redirected; refusing to cache it as another document`);
    }
    return response;
  },
};

const escapeRe = (s: string): string => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * The window pages of the landing (`/product`, `/docs/`, ... and `/terminal`), exactly as the Worker routes them: the
 * path with or without a trailing slash, plus any query. Deeper paths (`/docs/x`) are not landing pages. Derived from the
 * Worker's own list (worker/src/landingRoutes.ts), so the Worker, the build and this denylist cannot drift.
 */
export const LANDING_WINDOW_NAVIGATION = new RegExp(`^/(${LANDING_WINDOW_ROUTES.map(escapeRe).join("|")})/?(\\?.*)?$`);

/**
 * Navigations that must reach the network and never get the shell: the API and the relay (a response of either is
 * private, cookies and ciphertext frames, and is never stored in Cache Storage), the landing page and the privacy
 * policy page (`/privacy`, a static page of the Worker, not an SPA route). `/` is the landing page when the request has no session cookie and `/home` always is, and only the Worker can tell: a cached
 * shell must not hide the landing from a signed-out visitor. The installed app starts at `/app` (the manifest), which
 * is cached like every other route. `/landing/` holds the landing's own files. The landing's window pages
 * (LANDING_WINDOW_NAVIGATION) are Worker pages too; `/terminal` among them is the landing without a cookie and the app
 * with one, so like `/` it goes to the network before the shell (isWorkerDecidedNavigation).
 */
export const NAVIGATION_DENYLIST: readonly RegExp[] = [
  /^\/api\//,
  /^\/relay\//,
  // Workbox matches a denylist entry against pathname + search, so each landing entry allows a query string (`/?utm_source=x`).
  /^\/(\?.*)?$/,
  /^\/home\/?(\?.*)?$/,
  /^\/landing(\/|\?|$)/,
  /^\/privacy(\/|\?|$)/,
  LANDING_WINDOW_NAVIGATION,
];

/**
 * Runtime caching routes. None, on purpose: the only things in Cache Storage are the precached build
 * assets. Adding a route here needs a security review; a test fails if one matches /api or /relay.
 */
export const RUNTIME_CACHE_ROUTES: readonly { readonly pattern: RegExp; readonly handler: string }[] = [];

/** True when a navigation to `pathname` (plus `search`, as Workbox matches it) may be answered with the cached shell. */
export function isShellNavigation(pathname: string, search = ""): boolean {
  const target = pathname + search;
  return !NAVIGATION_DENYLIST.some((pattern) => pattern.test(target));
}

/** True for a navigation to exactly `/` (any query). The Worker decides what it is; see rootNavigation.ts. */
export function isRootNavigation(pathname: string): boolean {
  return pathname === "/";
}

/**
 * True for the navigations only the Worker can answer, because the answer depends on the session cookie: `/` and the
 * landing windows the app also uses (`/terminal`, `/terminal/`). They go to the network first and fall back to the
 * precached shell offline (rootNavigation.ts).
 */
export function isWorkerDecidedNavigation(pathname: string): boolean {
  return isRootNavigation(pathname) || LANDING_ROUTES_SHARED_WITH_APP.some((route) => pathname === `/${route}` || pathname === `/${route}/`);
}

/** True for paths that must never be served from or written to a cache by the service worker. */
export function isNeverCached(pathname: string): boolean {
  return /^\/(api|relay)(\/|$)/.test(pathname);
}
