// The desktop's health in the footer: "CPU 34% · RAM 55%", amber with the reason while high usage lasts, and a list
// of the heavy processes the sessions started, each with the session that owns it. Read only: nothing is stopped
// from here. Hidden when the desktop does not advertise `hostHealth` or has no reading.
import { Link } from "@tanstack/react-router";
import type { HostHealth } from "@monoptah/protocol";
import { useState } from "react";
import { useCatalog } from "@/data";
import { safeLabel } from "@/features/accounts/pair/untrusted";
import { cn } from "@/lib/utils";
import { Icon } from "@/ui/Icon";
import { ResponsiveOverlay } from "@/ui/ResponsiveOverlay";
import { HEALTH_LABEL, chipText, formatBytes, memoryPercent, processName, reasonLabel } from "./model";
import { useHostHealth } from "./useHostHealth";

export function HostHealthChip({ desktopId }: { desktopId: string }) {
  const { enabled, data } = useHostHealth();
  const [open, setOpen] = useState(false);
  if (!enabled || !data) return null;
  const high = data.highUsage.active;
  const text = chipText(data);
  return (
    <>
      <button
        type="button"
        data-testid="health-chip"
        data-state={high ? "high" : "ok"}
        aria-label={`${HEALTH_LABEL}: ${text}`}
        onClick={() => setOpen(true)}
        className={cn(
          "inline-flex h-[22px] items-center gap-1.5 rounded-[6px] px-1.5 text-caption hover:bg-selection hover:text-content focus-visible:outline-2 focus-visible:outline-brand pointer-coarse:h-11 pointer-coarse:px-3",
          high && "text-viz-warning",
        )}
      >
        <Icon name={high ? "alert" : "metrics"} size={14} />
        <span>{text}</span>
      </button>
      {open ? <HostHealthDetails desktopId={desktopId} health={data} onClose={() => setOpen(false)} /> : null}
    </>
  );
}

function Row({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-baseline justify-between gap-3 py-1">
      <dt className="text-muted-text">{label}</dt>
      <dd className="tabular-nums">{value}</dd>
    </div>
  );
}

function HostHealthDetails({ desktopId, health, onClose }: { desktopId: string; health: HostHealth; onClose: () => void }) {
  const catalog = useCatalog();
  const titles = new Map((catalog.data?.sessions ?? []).map((session) => [session.id, session.title]));
  const memory = memoryPercent(health);
  return (
    <ResponsiveOverlay open onOpenChange={(next) => (next ? undefined : onClose())} title={HEALTH_LABEL} description="What this desktop is doing right now. Updates every few seconds while this page is open.">
      <div data-testid="health-details" className="flex flex-col gap-4 text-small">
        {health.highUsage.active ? (
          <p role="status" className="rounded-row border border-stroke px-3 py-2 text-viz-warning">
            {health.highUsage.reasons.length > 0 ? [...new Set(health.highUsage.reasons.map(reasonLabel))].join(", ") : "High usage"} for a while. A build or tool a session started may be the cause.
          </p>
        ) : null}
        <dl className="divide-y divide-stroke">
          <Row label="CPU" value={health.cpuPercent === null ? "Not available" : `${Math.round(health.cpuPercent)}%`} />
          <Row label="Memory" value={health.memory && memory !== null ? `${formatBytes(health.memory.usedBytes)} of ${formatBytes(health.memory.totalBytes)} (${memory}%)` : "Not available"} />
          {health.load ? <Row label="Load (1, 5, 15 min)" value={health.load.map((value) => value.toFixed(2)).join(" ")} /> : null}
        </dl>
        <section aria-labelledby="health-processes">
          <h3 id="health-processes" className="mb-1 font-medium">
            Heavy processes of your sessions
          </h3>
          {health.processes.length === 0 ? (
            <p className="text-muted-text">No session is running anything heavy.</p>
          ) : (
            <ul className="divide-y divide-stroke">
              {health.processes.map((process) => {
                const title = safeLabel(titles.get(process.sessionId) ?? "", 60, "A session");
                return (
                  <li key={process.pid} data-testid="health-process" className="flex items-center justify-between gap-3 py-2">
                    <div className="min-w-0">
                      <p className="truncate font-medium">
                        {processName(process.name)}
                        {process.agent ? <span className="ml-1.5 font-normal text-muted-text">agent</span> : null}
                      </p>
                      <Link to="/d/$desktopId/s/$sessionId" params={{ desktopId, sessionId: process.sessionId }} onClick={onClose} className="block truncate text-brand-text hover:underline">
                        {title}
                      </Link>
                    </div>
                    <div className="shrink-0 text-right tabular-nums text-muted-text">
                      <p>{Math.round(process.cpuPercent)}% CPU</p>
                      <p>{formatBytes(process.memoryBytes)}</p>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </section>
        <p className="text-caption text-muted-text">Only work started by zptah sessions is listed. Stopping a process is done on the desktop.</p>
      </div>
    </ResponsiveOverlay>
  );
}
