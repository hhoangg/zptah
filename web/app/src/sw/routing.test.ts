import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { generateURLVariations } from "workbox-precaching/utils/generateURLVariations.js";
import { NAVIGATION_DENYLIST, NAVIGATION_FALLBACK, RUNTIME_CACHE_ROUTES, isNeverCached, isShellNavigation, precacheShellUnderFallback, precacheableResponse } from "./routing";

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

  it("refuses to precache a redirected or failed response", () => {
    const ok = new Response("<html>", { status: 200 });
    expect(precacheableResponse(ok)).toBe(ok);
    const redirected = new Response("<html>landing", { status: 200 });
    Object.defineProperty(redirected, "redirected", { value: true });
    expect(precacheableResponse(redirected)).toBeNull();
    expect(precacheableResponse(new Response("", { status: 404 }))).toBeNull();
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
  it("registers exactly two routes: the network-first `/` route and the navigation route with the denylist", () => {
    expect(swSource.match(/registerRoute\(/g)).toHaveLength(2);
    expect(swSource).toContain("isRootNavigation(url.pathname)");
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
