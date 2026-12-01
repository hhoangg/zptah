// The Chief's machines at `/d/:desktopId/monos/chief/machines`: the owner's other desktops as the primary desktop last knew
// them. Read only: no control changes anything here, and a command for another machine is confirmed on the primary desktop.
// Every machine shows how old its data is ("as of 3 min ago"); a machine that is not connected is never drawn as live. All
// text is from another machine and is rendered as plain text.
import { Link } from "@tanstack/react-router";
import type { ChiefMachine, ChiefMachineRow } from "@monoptah/protocol";
import { BACK_LINK_CLASS, BackIcon, Group, MonoPage, RefreshButton } from "@/features/monos/MonoPage";
import { cn } from "@/lib/utils";
import { BetaBadge } from "@/ui/BetaBadge";
import { Badge } from "@/ui/badge";
import { DelayedSpinner } from "@/ui/DelayedSpinner";
import { EmptyState } from "@/ui/EmptyState";
import { Notice } from "@/ui/Notice";
import { ageText, isMachinesUnsupported, MACHINES_CONFIRM_NOTE, MACHINES_UNSUPPORTED_NOTE, rowsText, snapshotText, stateChips, useChiefMachines, type ChipTone } from "./machines";

const TONE_CLASS: Record<ChipTone, string> = {
  good: "text-additions",
  neutral: "text-muted-text",
  warn: "text-caution",
  bad: "text-deletions",
};

function Row({ row, now }: { row: ChiefMachineRow; now: number }) {
  const place = [row.project, row.branch].filter((part): part is string => !!part).join(" · ");
  return (
    <li data-testid="machine-row" className="flex items-start gap-2 py-1.5">
      <span className="min-w-0 flex-1">
        <span className="block truncate text-body font-medium wrap-anywhere">{row.title || "Untitled session"}</span>
        <span className="block truncate text-small text-muted-text wrap-anywhere">{place}</span>
      </span>
      <span className="flex shrink-0 flex-col items-end gap-0.5">
        {row.busy ? <Badge variant="outline">Busy</Badge> : null}
        <span className="text-caption text-muted-text">{ageText(now - row.updatedAt)}</span>
      </span>
    </li>
  );
}

function MachineCard({ machine, now }: { machine: ChiefMachine; now: number }) {
  const chips = stateChips(machine);
  const connected = machine.state === "connected";
  return (
    <section data-testid="machine" aria-label={machine.name} className="flex flex-col gap-2">
      <div className="flex items-center gap-2 px-1">
        <h2 className="min-w-0 flex-1 truncate text-title font-semibold wrap-anywhere">{machine.name}</h2>
        {chips.map((chip) => (
          <span key={chip.label} data-testid="machine-chip" className={cn("shrink-0 rounded-pill border border-stroke px-2 text-caption font-medium", TONE_CLASS[chip.tone])}>
            {chip.label}
          </span>
        ))}
      </div>
      <div className="flex flex-col gap-0.5 px-1 text-small text-muted-text">
        {connected ? null : <p data-testid="machine-stale">Not connected now. This is what the primary desktop last saw.</p>}
        {machine.reason ? <p data-testid="machine-reason">{machine.reason}</p> : null}
        {machine.lastSeenAgeMs !== undefined ? <p>Last seen {ageText(machine.lastSeenAgeMs)}</p> : null}
        <p data-testid="machine-snapshot-age">{snapshotText(machine)}</p>
        <p data-testid="machine-rows-age">{rowsText(machine)}</p>
      </div>
      <Group title="Monos">
        {machine.monos.length === 0 ? (
          <p className="py-1.5 text-small text-muted-text">No Monos shared.</p>
        ) : (
          <ul>
            {machine.monos.map((mono) => (
              <li key={mono.monoId} data-testid="machine-mono" className="py-1.5">
                <span className="flex items-center gap-2">
                  <span className="min-w-0 flex-1 truncate text-body font-medium wrap-anywhere">{mono.name}</span>
                  <span className="shrink-0 text-caption text-muted-text">{mono.status}</span>
                </span>
                {mono.projects.length > 0 ? <span className="block truncate text-small text-muted-text wrap-anywhere">{mono.projects.map((project) => project.name).join(", ")}</span> : null}
              </li>
            ))}
          </ul>
        )}
      </Group>
      <Group title="Sessions">
        {machine.rows.length === 0 ? (
          <p className="py-1.5 text-small text-muted-text">No sessions known.</p>
        ) : (
          <ul>
            {machine.rows.map((row) => (
              <Row key={row.sessionId} row={row} now={now} />
            ))}
          </ul>
        )}
        {machine.rowsCut ? <p className="py-1 text-caption text-muted-text">More sessions exist than are listed.</p> : null}
      </Group>
    </section>
  );
}

export function MachinesScreen({ desktopId }: { desktopId: string }) {
  const query = useChiefMachines();
  const data = query.data;
  const unsupported = isMachinesUnsupported(query.error);
  // The ages are as of the moment the answer arrived, so the fetch time is the clock.
  const now = query.dataUpdatedAt;
  return (
    <MonoPage
      testId="chief-machines"
      title="Machines"
      badge={<BetaBadge />}
      back={
        <Link to="/d/$desktopId/monos/chief/profile" params={{ desktopId }} aria-label="Back" className={BACK_LINK_CLASS}>
          <BackIcon />
        </Link>
      }
      actions={unsupported ? undefined : <RefreshButton onRefresh={() => void query.refetch()} refreshing={query.isFetching && !query.isPending} />}
    >
      {unsupported ? (
        <Notice variant="info">{MACHINES_UNSUPPORTED_NOTE}</Notice>
      ) : data ? (
        data.enabled !== true ? (
          <Notice variant="info">The Chief is off on the desktop.</Notice>
        ) : (data.machines ?? []).length === 0 ? (
          <EmptyState data-testid="machines-empty" icon="computer" title="No other machines linked" description="Link another desktop in the desktop app to see it here." />
        ) : (
          <>
            {(data.machines ?? []).map((machine) => (
              <MachineCard key={machine.id} machine={machine} now={now} />
            ))}
            <p className="px-1 text-small text-muted-text" data-testid="machines-note">
              {MACHINES_CONFIRM_NOTE}
            </p>
          </>
        )
      ) : query.isError ? (
        <Notice variant="error">{query.error.message || "Could not load the machines."}</Notice>
      ) : (
        <DelayedSpinner label="Loading the machines" className="m-6" />
      )}
    </MonoPage>
  );
}
