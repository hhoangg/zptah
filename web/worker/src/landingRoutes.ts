// The window pages of the landing (web/landing/src/html/page.mjs WINDOWS, without the Workshop at `/`). A module with no
// imports, so the web app's service worker (app/src/sw/routing.ts) can import the same list as the Worker
// (src/landing.ts): the places that route these paths cannot drift apart. web/wrangler.jsonc `run_worker_first` must list
// each route with and without the slash (app/vite-plugins/landing.test.ts checks it).

/**
 * The build writes landing/<route>/index.html for each; web/landing/test/build.test.mjs checks the build and this list
 * match, and worker/scripts/ensure-assets.mjs reads it for placeholder assets.
 */
export const LANDING_WINDOW_ROUTES = ["product", "download", "docs", "changelog", "about", "terminal", "chat", "iphone", "adopt", "trash"] as const;

/** Window routes the web app also uses: like `/`, the landing page without a session cookie and the app with one. */
export const LANDING_ROUTES_SHARED_WITH_APP: readonly string[] = ["terminal"];
