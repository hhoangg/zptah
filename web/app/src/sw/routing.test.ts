import { readFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PrecacheStrategy } from "workbox-precaching/PrecacheStrategy.js";
import { generateURLVariations } from "workbox-precaching/utils/generateURLVariations.js";
import { LANDING_ROUTES_SHARED_WITH_APP, LANDING_WINDOW_ROUTES } from "../../../worker/src/landingRoutes.ts";
import { NAVIGATION_DENYLIST, NAVIGATION_FALLBACK, RUNTIME_CACHE_ROUTES, isWorkerDecidedNavigation, isNeverCached, isShellNavigation, precacheShellUnderFallback, rejectRedirectedPrecache } from "./routing";

const swSource = readFileSync(path.resolve(import.meta.dirname, "../sw.ts"), "utf8");

describe("service worker routing config", () => {
  it("falls back to the shell cached under /app, a URL the asset server answers without a redirect", () => {
    // `/index.html` is redirected to `/`, which is the landing page without a session cookie: a worker installed on a
    // signed-out visit to /login cached the landing page as the shell and served it for /login on every reload.
    expect(NAVIGATION_FALLBACK).toBe("/app");
    expect(isShellNavigation(NAVIGATION_FALLBACK)).toBe(true);
  });

  it("precaches the built index.html under the fallback URL and keeps its revision", () => {
    const out = precacheShellUnderFallback([
      { url: "index.html", revision: "r1" },
      { url: "assets/app.js", revision: null },
    ]);
    expect(out).toEqual([
      { url: "app", revision: "r1" },
      { url: "assets/app.js", revision: null },
    ]);
    expect(new URL(out[0]!.url, "https://zptah.app/sw.js").pathname).toBe(NAVIGATION_FALLBACK);
    expect(() => precacheShellUnderFallback([{ url: "assets/app.js" }])).toThrow(/index\.html/);
  });

  // Through Workbox's real plugin chain: PrecacheStrategy adds copyRedirectedCacheableResponsesPlugin, which hides
  // `redirected` from any cacheWillUpdate hook, so the guard must act in fetchDidSucceed, on the original response.
  describe("redirect guard in the Workbox precache strategy", () => {
    afterEach(() => vi.unstubAllGlobals());

    function redirectedLanding(): Response {
      const res = new Response("<html>landing", { status: 200, headers: { "content-type": "text/html" } });
      Object.defineProperty(res, "redirected", { value: true });
      return res;
    }

    // Service worker globals jsdom lacks: a Cache Storage with nothing cached yet (so PrecacheStrategy fetches and puts on
    // install) and FetchEvent, which Workbox's StrategyHandler checks the event against.
    function stubCaches(): ReturnType<typeof vi.fn> {
      vi.stubGlobal("FetchEvent", class FetchEvent {});
      vi.stubGlobal("ExtendableEvent", TestExtendableEvent);
      const put = vi.fn(async () => undefined);
      const cache = { match: async () => undefined, put, keys: async () => [] };
      vi.stubGlobal("caches", { open: async () => cache, match: async () => undefined });
      return put;
    }

    class TestExtendableEvent {
      readonly type: string;
      constructor(type: string) {
        this.type = type;
      }
      waitUntil(): void {}
    }

    function precache(eventType: string): Promise<Response | undefined> {
      const strategy = new PrecacheStrategy({ plugins: [rejectRedirectedPrecache] });
      const event = new TestExtendableEvent(eventType) as unknown as ExtendableEvent;
      return strategy.handle({ request: new Request("https://zptah.app/app?__WB_REVISION__=r1"), event });
    }

    it("is a fetchDidSucceed hook, not cacheWillUpdate", () => {
      expect(Object.keys(rejectRedirectedPrecache)).toEqual(["fetchDidSucceed"]);
      expect(swSource).toContain("addPlugins([rejectRedirectedPrecache])");
    });

    it("fails the install, and caches nothing, when the shell fetch was redirected", async () => {
      const put = stubCaches();
      vi.stubGlobal("fetch", vi.fn(async () => redirectedLanding()));
      await expect(precache("install")).rejects.toThrow(/redirected/);
      expect(put).not.toHaveBeenCalled();
    });

    it("caches a direct shell answer on install", async () => {
      const put = stubCaches();
      vi.stubGlobal("fetch", vi.fn(async () => new Response("<html>app", { status: 200 })));
      expect((await precache("install"))?.status).toBe(200);
      expect(put).toHaveBeenCalledTimes(1);
    });

    it("passes a redirected answer through outside install (precache miss falling back to the network)", async () => {
      stubCaches();
      vi.stubGlobal("fetch", vi.fn(async () => redirectedLanding()));
      expect((await precache("fetch"))?.redirected).toBe(true);
    });
  });

  it.each(["/api/me", "/api/desktops/abc", "/relay/room", "/relay/", "/", "/home", "/home/", "/landing", "/landing/", "/landing/landing.css", "/?utm_source=hn", "/home?ref=x", "/home/?ref=x", "/landing?x=1", "/privacy", "/privacy/", "/privacy?x=1"])("denies the shell for %s", (target) => {
    // Workbox matches a denylist entry against pathname + search.
    const url = new URL(target, "https://zptah.app");
    expect(isShellNavigation(url.pathname, url.search)).toBe(false);
    expect(NAVIGATION_DENYLIST.some((pattern) => pattern.test(url.pathname + url.search))).toBe(true);
  });

  it.each(["/app", "/app?x=1", "/desktops", "/homework", "/landingpage", "/privacyx", "/d/dk1/s/s9", "/settings", "/settings/notifications", "/apiary", "/relayed"])("serves the shell for %s", (pathname) => {
    expect(isShellNavigation(pathname)).toBe(true);
  });

  // The landing's window pages are Worker pages: a visitor who once opened the app must still get them, not the shell.
  it.each(LANDING_WINDOW_ROUTES.flatMap((route) => [`/${route}`, `/${route}/`, `/${route}/?mono=sunny`, `/${route}?utm=x`]))("never answers the landing window %s with the shell", (target) => {
    const [pathname = "", search = ""] = target.split(/(?=\?)/);
    expect(isShellNavigation(pathname, search)).toBe(false);
  });

  it("covers every window route of the Worker, and only those paths (deeper ones stay app routes)", () => {
    expect(LANDING_WINDOW_ROUTES).toEqual(expect.arrayContaining(["product", "download", "docs", "changelog", "about", "terminal", "chat", "adopt", "trash"]));
    for (const pathname of ["/docs/x", "/chat/abc/def", "/terminal/s1", "/products", "/downloads", "/chatty"]) expect(isShellNavigation(pathname), pathname).toBe(true);
  });

  it("sends `/` and the landing windows the app shares (/terminal) to the network first, and nothing else", () => {
    expect(LANDING_ROUTES_SHARED_WITH_APP).toEqual(["terminal"]);
    for (const pathname of ["/", "/terminal", "/terminal/"]) expect(isWorkerDecidedNavigation(pathname), pathname).toBe(true);
    for (const pathname of ["/docs/", "/app", "/terminal/s1", "/home", "/login"]) expect(isWorkerDecidedNavigation(pathname), pathname).toBe(false);
  });

  it.each(["/api", "/api/me", "/relay", "/relay/x"])("never caches %s", (pathname) => {
    expect(isNeverCached(pathname)).toBe(true);
  });

  it("has no runtime caching route; if one is ever added, none may match /api or /relay", () => {
    expect(RUNTIME_CACHE_ROUTES).toEqual([]);
    // Guard for a future route: today the list is empty and this loop checks nothing.
    for (const route of RUNTIME_CACHE_ROUTES) {
      expect(route.pattern.test("/api/me")).toBe(false);
      expect(route.pattern.test("/relay/room")).toBe(false);
    }
  });
});

describe("sw.ts wiring", () => {
  it("registers exactly two routes: the network-first route (`/` and /terminal) and the navigation route with the denylist", () => {
    expect(swSource.match(/registerRoute\(/g)).toHaveLength(2);
    expect(swSource).toContain("isWorkerDecidedNavigation(url.pathname)");
    expect(swSource).toContain("new NavigationRoute(");
    expect(swSource).toContain("denylist: [...NAVIGATION_DENYLIST]");
  });

  it("uses no runtime strategy and no fetch handler of its own", () => {
    expect(swSource).not.toMatch(/workbox-strategies|NetworkFirst|CacheFirst|StaleWhileRevalidate|addEventListener\(\s*["']fetch["']/);
  });

  it("precaches without a directory index, so `/` is never answered with the shell by the precache route", () => {
    expect(swSource).toContain('directoryIndex: ""');
    // Behavior of that option in Workbox: no `index.html` variant is tried for a URL ending in `/`.
    const variants = (directoryIndex?: string) => [...generateURLVariations("https://zptah.app/", directoryIndex === undefined ? {} : { directoryIndex })].map((u) => new URL(u).pathname);
    expect(variants()).toContain("/index.html");
    expect(variants("")).not.toContain("/index.html");
  });

  it("does not skip waiting by itself, only on a SKIP_WAITING message", () => {
    const calls = swSource.match(/skipWaiting\(\)/g) ?? [];
    expect(calls).toHaveLength(1);
    expect(swSource).toMatch(/type\s*===\s*"SKIP_WAITING"/);
    expect(swSource).not.toMatch(/addEventListener\(\s*["']install["']/);
  });
});
