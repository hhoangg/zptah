// Text and numbers of the host health chip. Process names come from the desktop, so they are untrusted: plain text,
// capped, and stripped of hidden characters like every other desktop text (see `features/accounts/pair/untrusted`).
import type { HostHealth } from "@monoptah/protocol";
import { safeLabel } from "@/features/accounts/pair/untrusted";

/** How often the chip asks while the page is visible. The desktop reads at most every `intervalMs` anyway. */
export const HEALTH_POLL_MS = 5_000;

export const HEALTH_LABEL = "Desktop health";

const HIGH_REASON_LABELS: Readonly<Record<string, string>> = {
  cpu: "High CPU usage",
  memory: "Low available memory",
  stalls: "Slow response",
};

export function reasonLabel(reason: string): string {
  return HIGH_REASON_LABELS[reason] ?? "High usage";
}

/** "8.6 GB": decimal units, one decimal under 10. */
export function formatBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = Math.max(0, bytes);
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const text = unit === 0 || value >= 10 ? String(Math.round(value)) : value.toFixed(1);
  return `${text} ${units[unit]}`;
}

export function memoryPercent(health: HostHealth): number | null {
  if (!health.memory) return null;
  return Math.min(100, Math.round((100 * health.memory.usedBytes) / health.memory.totalBytes));
}

/** The chip's short text: "CPU 34% · RAM 55%", or the warning while high usage lasts. */
export function chipText(health: HostHealth): string {
  if (health.highUsage.active) return health.highUsage.reasons.length > 0 ? reasonLabel(health.highUsage.reasons[0] ?? "") : "High usage";
  const memory = memoryPercent(health);
  const parts = [health.cpuPercent === null ? null : `CPU ${Math.round(health.cpuPercent)}%`, memory === null ? null : `RAM ${memory}%`];
  const shown = parts.filter((part): part is string => part !== null);
  return shown.length > 0 ? shown.join(" · ") : HEALTH_LABEL;
}

export function processName(name: string): string {
  return safeLabel(name, 64, "process");
}
