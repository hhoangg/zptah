import type { HostHealth } from "@monoptah/protocol";
import { describe, expect, it } from "vitest";
import { chipText, formatBytes, memoryPercent, processName, reasonLabel } from "./model";

const calm: HostHealth = {
  cpuPercent: 34.4,
  memory: { usedBytes: 8_000_000_000, totalBytes: 16_000_000_000 },
  load: [1, 1, 1],
  highUsage: { active: false, reasons: [] },
  processes: [],
  intervalMs: 3000,
};

describe("host health text", () => {
  it("shows CPU and memory in the chip, and what is missing is left out", () => {
    expect(chipText(calm)).toBe("CPU 34% · RAM 50%");
    expect(chipText({ ...calm, cpuPercent: null })).toBe("RAM 50%");
    expect(chipText({ ...calm, cpuPercent: null, memory: null })).toBe("Desktop health");
  });

  it("names the reason while high usage lasts", () => {
    expect(chipText({ ...calm, highUsage: { active: true, reasons: ["memory"] } })).toBe("Low available memory");
    expect(chipText({ ...calm, highUsage: { active: true, reasons: [] } })).toBe("High usage");
    expect(reasonLabel("something-new")).toBe("High usage");
  });

  it("formats bytes in decimal units and caps the memory share at 100", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1_500_000)).toBe("1.5 MB");
    expect(formatBytes(900_000_000)).toBe("900 MB");
    expect(formatBytes(17_179_869_184)).toBe("17 GB");
    expect(memoryPercent({ ...calm, memory: { usedBytes: 20, totalBytes: 10 } })).toBe(100);
    expect(memoryPercent({ ...calm, memory: null })).toBeNull();
  });

  it("keeps a process name to plain, short text", () => {
    expect(processName("cargo")).toBe("cargo");
    expect(processName("a‮b".repeat(50)).length).toBeLessThanOrEqual(64);
    expect(processName("   ")).toBe("process");
  });
});
