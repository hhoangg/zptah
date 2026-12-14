import { describe, expect, it } from "vitest";
import { buildReport, type ReportInput } from "./report";

const TOKEN = ["ghp_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8"].join("");

const input = (over: Partial<ReportInput> = {}): ReportInput => ({
  description: "Sidebar is empty\nmore detail",
  desktopVersion: "0.9.1",
  screen: "/d/$desktopId/monos/$monoId",
  userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X)",
  logs: "",
  ...over,
});

describe("buildReport", () => {
  it("never lets a token into any output", () => {
    const report = buildReport(input({ description: `broke, token ${TOKEN}`, logs: `WARN https://ada:${TOKEN}@x.io\nAuthorization: Bearer ${TOKEN}` }));
    for (const out of [report.markdown, report.monoMessage, report.githubUrl, report.title]) {
      expect(out).not.toContain(TOKEN);
      expect(out).not.toContain("a1B2c3D4");
    }
  });

  it("lists the app, browser, desktop version and screen, and omits an empty log section", () => {
    const { markdown } = buildReport(input());
    expect(markdown.startsWith("Sidebar is empty")).toBe(true);
    expect(markdown).toContain("**Desktop version:** 0.9.1");
    expect(markdown).toContain("**Screen:** /d/$desktopId/monos/$monoId");
    expect(markdown).not.toContain("Recent errors");
  });

  it("keeps the GitHub URL short and keeps the newest log lines", () => {
    const logs = Array.from({ length: 5000 }, (_, n) => `WARN something odd happened ${n}`).join("\n");
    const { githubUrl } = buildReport(input({ logs }));
    expect(githubUrl.length).toBeLessThanOrEqual(6_500);
    const url = new URL(githubUrl);
    expect(url.searchParams.get("template")).toBe("bug_report.yml");
    expect(url.searchParams.get("title")).toBe("[Bug] Sidebar is empty");
    expect(url.searchParams.get("logs")).toContain("happened 4999");
    expect(url.searchParams.has("os")).toBe(false);
  });

  it("asks the Mono to fix it and carries the report", () => {
    const { monoMessage } = buildReport(input());
    expect(monoMessage).toContain("fix it");
    expect(monoMessage).toContain("Sidebar is empty");
  });

  it("titles an empty description", () => {
    expect(buildReport(input({ description: "  " })).title).toBe("[Bug] Bug report");
  });
});
