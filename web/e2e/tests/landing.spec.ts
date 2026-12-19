// `/` is the landing page without a session cookie and the app with one; `/home` is always the landing page; the landing's
// window pages (`/docs/`, `/download/`, `/terminal`, ...) are landing pages for everyone; the installed app's start_url (`/app`)
// goes to /login when signed out. The Worker decides (web/worker/src/landing.ts).
import { test, expect } from "../lib/fixtures.ts";
import { origin } from "../lib/env.ts";

/** The h1 of the landing (web/landing/src/html/page.mjs, the Workshop window). */
const HEADING = /Your AI coding agents,\s*one cozy workshop\./;

test.describe("landing page routing", () => {
  test("/ without a cookie is the landing page, with working app links, and it throws no console error", async ({ browser }) => {
    const context = await browser.newContext({ baseURL: origin() });
    const page = await context.newPage();
    const problems: string[] = [];
    page.on("console", (message) => {
      if (message.type() === "error") problems.push(message.text());
    });
    page.on("pageerror", (error) => problems.push(error.message));
    await page.goto("/");
    await expect(page.getByRole("heading", { level: 1, name: HEADING })).toBeVisible();
    await expect(page.locator('[data-win="home"]').getByRole("link", { name: "Get started" })).toHaveAttribute("href", "/register");
    await page.goto("/home");
    await expect(page.getByRole("heading", { level: 1, name: HEADING })).toBeVisible();
    // The Download window holds the web companion's sign-up and sign-in.
    await page.goto("/download/");
    const download = page.locator('[data-win="pricing"]');
    await expect(download).toBeVisible();
    await expect(download.getByRole("link", { name: "Sign in" })).toHaveAttribute("href", "/login");
    await expect(download.getByRole("link", { name: "Get started" })).toHaveAttribute("href", "/register");
    expect(problems).toEqual([]);
    await download.getByRole("link", { name: "Sign in" }).click();
    await expect(page).toHaveURL(/\/login/);
    await page.goto("/");
    await page.locator('[data-win="home"]').getByRole("link", { name: "Get started" }).click();
    await expect(page).toHaveURL(/\/register/);
    await context.close();
  });

  test("each window route is its own landing page with that window open, and a deeper path is the app", async ({ browser }) => {
    const context = await browser.newContext({ baseURL: origin() });
    const page = await context.newPage();
    const problems: string[] = [];
    page.on("pageerror", (error) => problems.push(error.message));
    for (const [path, win] of [["/docs/", "docs"], ["/product", "product"], ["/changelog/", "changelog"], ["/terminal", "terminal"]] as const) {
      const response = await page.goto(path);
      expect(response?.status(), path).toBe(200);
      await expect(page.locator('meta[name="zptah-window"]'), path).toHaveAttribute("content", win);
      await expect(page.locator(`[data-win="${win}"]`), path).toBeVisible();
    }
    expect(problems).toEqual([]);
    await page.goto("/docs/nope/deeper");
    await expect(page.locator('meta[name="zptah-window"]')).toHaveCount(0);
    await context.close();
  });

  test("/app without a session goes to the sign-in page", async ({ browser }) => {
    const context = await browser.newContext({ baseURL: origin() });
    const page = await context.newPage();
    await page.goto("/app");
    await expect(page).toHaveURL(/\/login/);
    await context.close();
  });

  test("the manifest starts at /app", async ({ request }) => {
    const manifest = (await (await request.get(`${origin()}/manifest.webmanifest`)).json()) as { start_url: string; scope: string };
    expect(manifest.start_url).toBe("/app");
    expect(manifest.scope).toBe("/");
  });

  test("/ with a session cookie is the app, not the landing page (the Worker only checks that the cookie is present)", async ({ browser }) => {
    const context = await browser.newContext({ baseURL: origin() });
    await context.addCookies([{ name: "__Host-mc_session", value: "present-but-not-valid", domain: new URL(origin()).hostname, path: "/", httpOnly: true, secure: true }]);
    const page = await context.newPage();
    await page.goto("/");
    // The app's own auth guard rejects the made-up session and sends it to /login; the landing page would stay on `/`.
    await expect(page).toHaveURL(/\/login/);
    await expect(page.getByRole("heading", { level: 1, name: HEADING })).toHaveCount(0);
    await context.close();
  });

  test("/terminal with a session cookie is still the landing's Terminal window (the app has no /terminal route)", async ({ browser }) => {
    const context = await browser.newContext({ baseURL: origin() });
    await context.addCookies([{ name: "__Host-mc_session", value: "present-but-not-valid", domain: new URL(origin()).hostname, path: "/", httpOnly: true, secure: true }]);
    const page = await context.newPage();
    for (const target of ["/terminal", "/terminal/"]) {
      await page.goto(target);
      await expect(page, target).toHaveURL(new RegExp(`${target}$`));
      await expect(page.locator('meta[name="zptah-window"]'), target).toHaveAttribute("content", "terminal");
      await expect(page.locator('[data-win="terminal"]'), target).toBeVisible();
    }
    await context.close();
  });

  test("with the service worker installed, /, /?utm=x and the window routes for a signed-out visitor are still the landing page", async ({ browser }) => {
    const context = await browser.newContext({ baseURL: origin() });
    const page = await context.newPage();
    await page.goto("/login");
    const ready = await page.evaluate(async () => {
      if (!("serviceWorker" in navigator)) return false;
      const registration = await Promise.race([navigator.serviceWorker.ready.then(() => true), new Promise<boolean>((resolve) => setTimeout(() => resolve(false), 8000))]);
      return registration;
    });
    test.skip(!ready, "the app did not register a service worker in this harness");
    for (const target of ["/", "/?utm=x", "/home?ref=y"]) {
      await page.goto(target);
      await expect(page.getByRole("heading", { level: 1, name: HEADING }), target).toBeVisible();
    }
    // The landing's window pages are denylisted from the cached shell (sw/routing.ts).
    for (const [target, win] of [["/docs/", "docs"], ["/download/?ref=y", "download"], ["/chat/?mono=sunny", "chat"], ["/terminal", "terminal"], ["/terminal/", "terminal"]] as const) {
      await page.goto(target);
      await expect(page.locator('meta[name="zptah-window"]'), target).toHaveAttribute("content", win);
    }
    await context.close();
  });
});
