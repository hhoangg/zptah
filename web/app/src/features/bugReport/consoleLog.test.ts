import { afterEach, describe, expect, it, vi } from "vitest";
import { clearConsoleLog, installConsoleLog, recentLogText } from "./consoleLog";

const TOKEN = ["ghp_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8"].join("");

let stop = () => {};
afterEach(() => {
  stop();
  clearConsoleLog();
});

describe("console log", () => {
  it("records errors and warnings with secrets already removed, and still logs to the console", () => {
    const original = vi.spyOn(console, "error").mockImplementation(() => {});
    stop = installConsoleLog();
    console.error("push failed", { token: TOKEN }, new Error(`bad ${TOKEN}`));
    const text = recentLogText();
    expect(text).toContain("push failed");
    expect(text).not.toContain("a1B2c3D4");
    expect(original).toHaveBeenCalled();
    original.mockRestore();
  });

  it("keeps only the newest 50 lines", () => {
    const original = vi.spyOn(console, "warn").mockImplementation(() => {});
    stop = installConsoleLog();
    for (let n = 0; n < 80; n += 1) console.warn(`line ${n}`);
    const text = recentLogText();
    expect(text.split("\n")).toHaveLength(50);
    expect(text).toContain("line 79");
    expect(text).not.toMatch(/line 0$/m);
    original.mockRestore();
  });
});
