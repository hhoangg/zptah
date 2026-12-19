// The window pages of the landing (web/landing/src/html/page.mjs WINDOWS, without the Workshop at `/`). A module with no
// imports, so the web app's service worker (app/src/sw/routing.ts) can import the same list as the Worker
// (src/landing.ts): the places that route these paths cannot drift apart. web/wrangler.jsonc `run_worker_first` must list
// each route with and without the slash (app/vite-plugins/landing.test.ts checks it).

/**
 * The build writes landing/<route>/index.html for each; web/landing/test/build.test.mjs checks the build and this list
 * match, and worker/scripts/ensure-assets.mjs reads it for placeholder assets.
 */
export const LANDING_WINDOW_ROUTES = ["product", "download", "docs", "changelog", "about", "terminal", "chat", "iphone", "adopt", "trash"] as const;

// None of these is a route of the web app (its terminals live under /d/$desktopId/), so every one is a public landing
// page for everyone, cookie or not. A route the app also needs would have to be taken out of this list.
