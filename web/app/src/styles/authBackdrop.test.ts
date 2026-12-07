import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

const css = readFileSync(resolve(import.meta.dirname, "index.css"), "utf8");

const hex = (h: string) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));

describe("sign-in backdrop and the html background above the document", () => {
  const backdrop = /\.auth-backdrop\s*{\s*background:\s*radial-gradient\(\s*(\d+)px\s+(\d+)px\s+at\s+50%\s+(-?\d+)px,\s*rgba\(\s*(\d+),\s*(\d+),\s*(\d+),\s*([\d.]+)\s*\),\s*transparent\s+(\d+)%\s*\),\s*(#[0-9a-fA-F]{6})\s*;/.exec(css);
  const htmlRule = /html:has\(\.auth-backdrop\)\s*{\s*background:\s*(#[0-9a-fA-F]{6})\s*;/.exec(css);

  it("has both rules", () => {
    expect(backdrop).not.toBeNull();
    expect(htmlRule).not.toBeNull();
  });

  // WebKit paints the status bar strip with the html background, so it has to equal the glow at the top centre.
  it("matches the glow colour at the top centre of the document", () => {
    const [, , ry, cy, r, g, b, alpha, stop, base] = (backdrop as RegExpExecArray).map((v) => v ?? "");
    const dist = Math.abs(Number(cy)) / Number(ry);
    const t = Math.min(1, dist / (Number(stop) / 100));
    const a = Number(alpha) * (1 - t);
    const under = hex(base ?? "#000000");
    const rgb = [r, g, b].map(Number);
    const expected = rgb.map((c, i) => c * a + (under[i] ?? 0) * (1 - a));
    const actual = hex((htmlRule as RegExpExecArray)[1] ?? "");
    actual.forEach((v, i) => expect(Math.abs(v - (expected[i] ?? NaN))).toBeLessThanOrEqual(1));
  });
});
