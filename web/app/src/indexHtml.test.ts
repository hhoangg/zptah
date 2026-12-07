import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

const html = readFileSync(resolve(import.meta.dirname, "..", "index.html"), "utf8");
const meta = (name: string) => new RegExp(`<meta\\s+name="${name}"\\s+content="([^"]*)"`).exec(html)?.[1];

describe("index.html iOS home-screen meta", () => {
  // iOS 26: "black-translucent" paints from y=0 but makes the layout viewport 48pt shorter than the screen, which cuts
  // off the composer (#158). Since iOS 26.1 a status bar style tag is reported to add a system scrim ("default" shows as
  // a light band over a dark page). WebKit calls the key deprecated: without it the status bar takes the page colour
  // (WebKit bug 317153). Do not add the tag back. Comments are ignored, so the explanation can name the tag.
  it("has no status bar style tag", () => {
    const withoutComments = html.replace(/<!--[\s\S]*?-->/g, "");
    expect(withoutComments).not.toMatch(/<meta\b[^>]*apple-mobile-web-app-status-bar-style/i);
  });
  // Without viewport-fit=cover the safe-area bottom reads 0 and the composer lands in the home indicator zone.
  it("keeps viewport-fit=cover", () => {
    expect(meta("viewport")).toContain("viewport-fit=cover");
  });
});

describe("index.html favicon links", () => {
  const hrefs = [...html.matchAll(/<link\s[^>]*rel="(?:icon|apple-touch-icon)"[^>]*>/g)].map((m) => /href="([^"]+)"/.exec(m[0])?.[1] as string);
  it("links the ico, svg and apple-touch icons", () => {
    expect(hrefs).toEqual(["/favicon.ico", "/favicon.svg", "/apple-touch-icon.png"]);
  });
  // A link to a file that is not in public/ would fall through to the SPA fallback and return the shell as the icon.
  const manifest = JSON.parse(readFileSync(resolve(import.meta.dirname, "..", "public", "manifest.webmanifest"), "utf8")) as { icons: { src: string }[] };
  it("points every link at a file in public/", () => {
    for (const href of [...hrefs, ...manifest.icons.map((i) => i.src)]) expect(() => readFileSync(resolve(import.meta.dirname, "..", "public", href.slice(1)))).not.toThrow();
  });
});
