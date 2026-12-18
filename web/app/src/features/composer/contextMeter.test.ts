import { describe, expect, it } from "vitest";
import { compactBlockedReason, contextMeter, formatTokens, isMonoConversation } from "./contextMeter";

const claude = { contextUsed: 351_000, contextWindow: 1_000_000, contextThreshold: 400_000, compactWindow: "standard", compactWindowOverride: null } as const;

describe("formatTokens", () => {
  it("writes counts as the desktop does", () => {
    expect(formatTokens(0)).toBe("0");
    expect(formatTokens(950)).toBe("950");
    expect(formatTokens(9_500)).toBe("9.5K");
    expect(formatTokens(10_000)).toBe("10K");
    expect(formatTokens(351_000)).toBe("351K");
    expect(formatTokens(400_000)).toBe("400K");
    expect(formatTokens(1_000_000)).toBe("1M");
    expect(formatTokens(1_500_000)).toBe("1.5M");
  });
});

describe("contextMeter", () => {
  it("measures a Claude conversation against its compact point and names the window", () => {
    const meter = contextMeter(claude)!;
    expect(meter.detail).toBe("351K / 400K before compact · max 1M");
    expect(meter.ratio).toBeCloseTo(0.8775, 4);
    expect(meter.percent).toBe(88);
    expect(meter.tick).toBeCloseTo(0.4, 6);
    expect(meter.fill).toBeCloseTo(0.351, 6);
    expect(meter.level).toBe("warn");
    expect(meter.window).toBe("standard");
    expect(meter.own).toBeNull();
  });

  it("has no earlier compact point at the full window or for another harness", () => {
    const full = contextMeter({ ...claude, contextThreshold: 1_000_000, compactWindow: "full", compactWindowOverride: "full" })!;
    expect(full.tick).toBeNull();
    expect(full.detail).toBe("351K / 1M tokens");
    expect(full.own).toBe("full");
    const codex = contextMeter({ contextUsed: 100_000, contextWindow: 272_000, contextThreshold: 272_000 })!;
    expect(codex.tick).toBeNull();
    expect(codex.detail).toBe("100K / 272K tokens");
    expect(codex.window).toBeNull();
    // A desktop that sends no threshold compacts at the window.
    expect(contextMeter({ contextUsed: 100_000, contextWindow: 272_000 })!.threshold).toBe(272_000);
  });

  it("says there is room below 60 percent of the compact point and warns above 80", () => {
    const at = (used: number) => contextMeter({ ...claude, contextUsed: used })!;
    expect(at(239_999).level).toBe("roomy");
    expect(at(239_999).hint).toBe("You have plenty of room.");
    expect(at(240_000).level).toBe("steady");
    expect(at(240_000).hint).toBeNull();
    expect(at(320_000).level).toBe("steady");
    expect(at(320_001).level).toBe("warn");
    expect(at(320_001).hint).toMatch(/Compact it now/);
  });

  it("never reads past the compact point and never goes below zero", () => {
    expect(contextMeter({ ...claude, contextUsed: 900_000 })!.ratio).toBe(1);
    expect(contextMeter({ ...claude, contextUsed: 900_000 })!.percent).toBe(100);
    expect(contextMeter({ ...claude, contextUsed: -5 })!.used).toBe(0);
    // A threshold above the window is cut to it.
    expect(contextMeter({ ...claude, contextThreshold: 2_000_000 })!.tick).toBeNull();
  });

  it("is hidden while the usage is unknown", () => {
    expect(contextMeter(undefined)).toBeNull();
    expect(contextMeter({})).toBeNull();
    expect(contextMeter({ contextUsed: 10 })).toBeNull();
    expect(contextMeter({ contextUsed: 10, contextWindow: 0 })).toBeNull();
  });
});

describe("compactBlockedReason", () => {
  const free = { readOnly: false, offline: false, busy: false, supported: true, row: { available: true } };
  it("allows a compact only when nothing stands in the way", () => {
    expect(compactBlockedReason(free)).toBeNull();
  });
  it("names the first thing that does", () => {
    expect(compactBlockedReason({ ...free, readOnly: true, busy: true })).toMatch(/Ask for control/);
    expect(compactBlockedReason({ ...free, offline: true })).toMatch(/Reconnect/);
    expect(compactBlockedReason({ ...free, busy: true })).toMatch(/Wait for the current turn/);
    expect(compactBlockedReason({ ...free, supported: false })).toMatch(/cannot compact from the web/);
    expect(compactBlockedReason({ ...free, row: undefined })).toMatch(/Checking/);
  });
  it("passes on the desktop's own reason", () => {
    expect(compactBlockedReason({ ...free, row: { available: false, reason: "Wait for queued messages" } })).toBe("Wait for queued messages");
    expect(compactBlockedReason({ ...free, row: { available: false } })).toMatch(/not available/);
  });
});

describe("isMonoConversation", () => {
  it("is true for a Mono's chat, the Chief and a session owned by a Mono", () => {
    expect(isMonoConversation("mono:m1", undefined)).toBe(true);
    expect(isMonoConversation("chief", undefined)).toBe(true);
    expect(isMonoConversation("sess-1", { monoId: "m1" })).toBe(true);
  });

  it("is false for a normal session", () => {
    expect(isMonoConversation("sess-1", {})).toBe(false);
    expect(isMonoConversation("sess-1", undefined)).toBe(false);
  });
});
