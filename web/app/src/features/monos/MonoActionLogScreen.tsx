// The action log page `/d/:desktopId/monos/:monoId/profile/log`: the Mono's audit trail (`mono.actionLog`). Every
// action of the Mono that changed something, newest first: what it did, why and based on what, the level it ran at
// when it was not Act (only rows written before levels were removed carry Observe or Propose), and who approved it
// and when. Filtered by class and outcome. Read only: the desktop keeps the trail
// never changes a row, keeps them 180 days and masks known secret shapes before a row is written.
import type { MonoActionEntry } from "@monoptah/protocol";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { useLinkQuery } from "@/data";
import { Button } from "@/ui/button";
import { DelayedSpinner } from "@/ui/DelayedSpinner";
import { Notice } from "@/ui/Notice";
import { BACK_LINK_CLASS, BackIcon, Group, MonoPage, RefreshButton } from "./MonoPage";

const PAGE = 50;
const SELECT_CLASS = "min-h-11 min-w-0 flex-1 rounded-row border border-stroke bg-transparent px-2 text-row pointer-fine:min-h-9";

function time(at: number): string {
  return new Date(at).toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

/** The meta line of a row: when, what became of it, its level (only an old Observe or Propose row), the class and who approved it. */
export function metaLine(entry: MonoActionEntry): string {
  const parts = [time(entry.at), entry.outcomeLabel];
  if (entry.level !== "act") parts.push(`${entry.levelLabel} level`);
  parts.push(entry.classLabel);
  if (entry.approverLabel) parts.push(entry.approvedAt ? `approved by ${entry.approverLabel} at ${time(entry.approvedAt)}` : entry.approverLabel);
  return parts.join(" · ");
}

function notes(entry: MonoActionEntry): string[] {
  const out: string[] = [];
  if (entry.why) out.push(`Why: ${entry.why}`);
  if (entry.basedOn) out.push(`Based on: ${entry.basedOn}`);
  if (entry.task) out.push(`Task: ${entry.task}`);
  if (entry.ruleTitle ?? entry.rule) out.push(`Hard rule: ${entry.ruleTitle ?? entry.rule}`);
  if (entry.result) out.push(`Result: ${entry.result}`);
  return out;
}

type LogParams = { monoId: string; limit: number; class?: string; outcome?: MonoActionEntry["outcome"]; before?: number };

function Row({ entry }: { entry: MonoActionEntry }) {
  const warn = entry.outcome === "failed" || entry.outcome === "refused" || entry.outcome === "declined";
  return (
    <li className="flex flex-col gap-0.5 border-b border-stroke px-1 py-2 last:border-b-0" data-testid={`mono-action-${entry.seq}`}>
      <p className="text-row break-words">{entry.what}</p>
      <p className={warn ? "text-meta text-destructive" : "text-meta text-muted-text"}>{metaLine(entry)}</p>
      {notes(entry).map((note) => (
        <p key={note} className="text-meta break-words text-muted-text">
          {note}
        </p>
      ))}
    </li>
  );
}

/** The rows after `entries`, and a button for the page after those: each page asks for rows older than the last one shown. */
function Older({ params, last, more }: { params: Omit<LogParams, "before">; last: number; more: boolean }) {
  const [open, setOpen] = useState(false);
  if (!more) return null;
  if (!open) {
    return (
      <li className="px-1 py-2">
        <Button type="button" size="sm" variant="ghost" onClick={() => setOpen(true)}>
          Show older
        </Button>
      </li>
    );
  }
  return <OlderPage params={params} before={last} />;
}

function OlderPage({ params, before }: { params: Omit<LogParams, "before">; before: number }) {
  const page = useLinkQuery("mono.actionLog", { ...params, before }, { staleTime: 0 });
  const entries = page.data?.entries ?? [];
  if (page.error) {
    return (
      <li className="px-1 py-2">
        <Notice variant="error">{page.error instanceof Error && page.error.message ? page.error.message : "Could not read the log."}</Notice>
      </li>
    );
  }
  if (!page.data) return <li className="px-1 py-2"><DelayedSpinner label="Loading older actions" /></li>;
  return (
    <>
      {entries.map((entry) => (
        <Row key={entry.seq} entry={entry} />
      ))}
      {entries.length > 0 ? <Older params={params} last={entries[entries.length - 1]!.seq} more={page.data.more} /> : null}
    </>
  );
}

export function MonoActionLogScreen({ desktopId, monoId }: { desktopId: string; monoId: string }) {
  const [klass, setKlass] = useState("");
  const [outcome, setOutcome] = useState("");
  const params: Omit<LogParams, "before"> = {
    monoId,
    limit: PAGE,
    ...(klass ? { class: klass } : {}),
    ...(outcome ? { outcome: outcome as MonoActionEntry["outcome"] } : {}),
  };
  const log = useLinkQuery("mono.actionLog", params, { staleTime: 0, refetchOnMount: "always" });
  const entries = log.data?.entries ?? [];
  const filtered = Boolean(klass || outcome);

  return (
    <MonoPage
      testId="mono-action-log"
      title="Action log"
      back={
        <Link to="/d/$desktopId/monos/$monoId/profile" params={{ desktopId, monoId }} aria-label="Back" className={BACK_LINK_CLASS}>
          <BackIcon />
        </Link>
      }
      actions={<RefreshButton onRefresh={() => void log.refetch()} refreshing={log.isFetching && !log.isPending} />}
    >
      <p className="px-1 text-small text-muted-text">What the Mono changed, why, and who approved it. Rows are never edited; they are kept for 180 days.</p>
      <div className="flex gap-2 px-1">
        <select
          aria-label="Filter by kind of action"
          className={SELECT_CLASS}
          value={klass}
          onChange={(event) => {
            setKlass(event.target.value);
          }}
        >
          <option value="">All actions</option>
          {(log.data?.classes ?? []).map((c) => (
            <option key={c.id} value={c.id}>
              {c.label}
            </option>
          ))}
        </select>
        <select
          aria-label="Filter by outcome"
          className={SELECT_CLASS}
          value={outcome}
          onChange={(event) => {
            setOutcome(event.target.value);
          }}
        >
          <option value="">All outcomes</option>
          {(log.data?.outcomes ?? []).map((o) => (
            <option key={o.id} value={o.id}>
              {o.label}
            </option>
          ))}
        </select>
      </div>
      {log.error ? <Notice variant="error">{log.error instanceof Error && log.error.message ? log.error.message : "Could not read the log."}</Notice> : null}
      {log.data ? (
        entries.length === 0 ? (
          <p className="px-1 text-small text-muted-text">{filtered ? "Nothing matches these filters." : "Every change the Mono makes through the app shows up here."}</p>
        ) : (
          <Group title="Actions">
            <ul className="flex flex-col" data-testid="mono-action-log-list">
              {entries.map((entry) => (
                <Row key={entry.seq} entry={entry} />
              ))}
              {/* Keyed by the filters, so changing one starts again from the newest rows. */}
              <Older key={`${klass}|${outcome}`} params={params} last={entries[entries.length - 1]!.seq} more={log.data.more} />
            </ul>
          </Group>
        )
      ) : log.isPending ? (
        <DelayedSpinner label="Loading the log" className="m-6" />
      ) : null}
    </MonoPage>
  );
}
