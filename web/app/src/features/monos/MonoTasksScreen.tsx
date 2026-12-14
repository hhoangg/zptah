// The Mono tasks page `/d/:desktopId/monos/:monoId/profile/tasks`: the Mono's task board, the work state it tracks
// (open PRs, waiting for CI or a review, waiting for your decision), apart from Today. Items waiting for the user come
// first. A Control device marks items done, reopens, reprioritizes or deletes them and leaves notes for the Mono, the
// same changes as the desktop's Mono tasks tab (`mono.boardUpdate`); a read-only device only reads.
import type { MonoBoardItem } from "@monoptah/protocol";
import { useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { linkKey, useLinkMutation, useLinkQuery } from "@/data";
import { useReadOnly } from "@/features/sessions/WorkspaceFrame";
import { Button } from "@/ui/button";
import { ConfirmDialog } from "@/ui/ConfirmDialog";
import { DelayedSpinner } from "@/ui/DelayedSpinner";
import { Icon } from "@/ui/Icon";
import { Notice } from "@/ui/Notice";
import { BACK_LINK_CLASS, BackIcon, Group, MonoPage, RefreshButton } from "./MonoPage";

type Priority = MonoBoardItem["priority"];
type Change = { action: "done" | "reopen" | "delete" } | { action: "priority"; priority: Priority } | { action: "note"; body: string };

/** The lanes of the board, in order. */
export const LANES = ["Waiting for your decision", "In progress", "Waiting", "To do", "Closed"] as const;

export function laneOf(item: MonoBoardItem): number {
  if (item.state === "done" || item.state === "dropped") return 4;
  if (item.needsUser) return 0;
  if (item.state === "doing") return 1;
  if (item.state === "waiting") return 2;
  return 3;
}

const NEXT_PRIORITY: Record<Priority, Priority> = { normal: "high", high: "low", low: "normal" };

function meta(item: MonoBoardItem): string {
  const parts: string[] = [];
  if (item.needsUser) parts.push("waiting for you");
  else if (item.waitingOn) parts.push(`waiting on ${item.waitingOn}`);
  if (item.checkAt) parts.push(`check ${item.checkAt.replace("T", " ")}`);
  if (item.priority !== "normal") parts.push(`${item.priority} priority`);
  if (item.state === "done" || item.state === "dropped") parts.push(item.state);
  return parts.join(" · ");
}

function failure(error: unknown): string {
  return error instanceof Error && error.message ? error.message : "Could not change the task.";
}

export function MonoTasksScreen({ desktopId, monoId }: { desktopId: string; monoId: string }) {
  const board = useLinkQuery("mono.board", { monoId }, { staleTime: 0, refetchOnMount: "always" });
  const update = useLinkMutation("mono.boardUpdate");
  const queryClient = useQueryClient();
  const readOnly = useReadOnly();
  const [showClosed, setShowClosed] = useState(false);
  const [noteFor, setNoteFor] = useState<string | null>(null);
  const [note, setNote] = useState("");
  const [deleteFor, setDeleteFor] = useState<MonoBoardItem | null>(null);
  const [error, setError] = useState<string | null>(null);

  const send = async (id: string, change: Change) => {
    setError(null);
    try {
      const result = await update.mutateAsync({ monoId, id, ...change });
      queryClient.setQueryData(linkKey(desktopId, "mono.board", { monoId }), result);
    } catch (reason) {
      setError(failure(reason));
    }
  };

  const items = board.data?.items ?? [];
  const lanes: MonoBoardItem[][] = LANES.map(() => []);
  for (const item of items) lanes[laneOf(item)]!.push(item);
  // The response carries the real number of closed items; `items` holds only the newest few.
  const closed = board.data?.closed ?? lanes[4]!.length;

  return (
    <MonoPage
      testId="mono-tasks"
      title="Mono tasks"
      back={
        <Link to="/d/$desktopId/monos/$monoId/profile" params={{ desktopId, monoId }} aria-label="Back" className={BACK_LINK_CLASS}>
          <BackIcon />
        </Link>
      }
      actions={<RefreshButton onRefresh={() => void board.refetch()} refreshing={board.isFetching && !board.isPending} />}
    >
      {error ? <Notice variant="error">{error}</Notice> : null}
      {board.data ? (
        <>
          {board.data.open === 0 ? <p className="px-1 text-small text-muted-text">Nothing open. The Mono keeps PRs waiting for CI or review and anything waiting for your decision here.</p> : null}
          {lanes.map((lane, index) =>
            lane.length === 0 || (index === 4 && !showClosed) ? null : (
              <Group key={LANES[index]} title={`${LANES[index]} · ${lane.length}`}>
                <ul className="flex flex-col" data-testid={`mono-tasks-lane-${index}`}>
                  {lane.map((item) => {
                    const open = index !== 4;
                    return (
                      <li key={item.id} className="flex flex-col gap-1 border-b border-stroke py-2 last:border-b-0" data-testid={`mono-task-${item.id}`}>
                        <div className="flex items-start gap-2">
                          <div className="min-w-0 flex-1 px-1">
                            <p className={open ? "text-row" : "text-row text-muted-text line-through"}>{item.title}</p>
                            {meta(item) ? <p className="text-meta text-muted-text">{meta(item)}</p> : null}
                            {(item.notes ?? []).slice(-2).map((n) => (
                              <p key={`${n.at}-${n.body}`} className="text-meta text-muted-text">
                                {n.by === "user" ? "You" : n.by === "habit" ? "Habit run" : "Mono"}: {n.body}
                              </p>
                            ))}
                          </div>
                          {readOnly ? null : (
                            <div className="flex shrink-0 items-center gap-1">
                              {open ? (
                                <>
                                  <Button type="button" variant="circle" aria-label="Mark done" disabled={update.isPending} onClick={() => void send(item.id, { action: "done" })}>
                                    <Icon name="check" size={16} />
                                  </Button>
                                  <Button
                                    type="button"
                                    variant="circle"
                                    aria-label={`Priority: ${item.priority}. Change it`}
                                    disabled={update.isPending}
                                    onClick={() => void send(item.id, { action: "priority", priority: NEXT_PRIORITY[item.priority] })}
                                  >
                                    <Icon name="sparkle" size={16} />
                                  </Button>
                                </>
                              ) : (
                                <Button type="button" variant="circle" aria-label="Reopen" disabled={update.isPending} onClick={() => void send(item.id, { action: "reopen" })}>
                                  <Icon name="refresh" size={16} />
                                </Button>
                              )}
                              <Button
                                type="button"
                                variant="circle"
                                aria-label="Add a note for the Mono"
                                onClick={() => {
                                  setNoteFor(noteFor === item.id ? null : item.id);
                                  setNote("");
                                }}
                              >
                                <Icon name="note" size={16} />
                              </Button>
                              <Button type="button" variant="circle" aria-label="Delete" disabled={update.isPending} onClick={() => setDeleteFor(item)}>
                                <Icon name="trash" size={16} />
                              </Button>
                            </div>
                          )}
                        </div>
                        {noteFor === item.id && !readOnly ? (
                          <form
                            className="flex items-center gap-2 px-1"
                            onSubmit={(event) => {
                              event.preventDefault();
                              const body = note.trim();
                              if (!body) return;
                              setNoteFor(null);
                              void send(item.id, { action: "note", body });
                            }}
                          >
                            <input
                              aria-label="Note for the Mono"
                              className="min-h-11 min-w-0 flex-1 rounded-row border border-stroke bg-fill px-3 text-row pointer-fine:min-h-9"
                              maxLength={2000}
                              value={note}
                              onChange={(event) => setNote(event.target.value)}
                              placeholder="A note for the Mono"
                            />
                            <Button type="submit" size="sm" disabled={!note.trim() || update.isPending}>
                              Add note
                            </Button>
                          </form>
                        ) : null}
                      </li>
                    );
                  })}
                </ul>
              </Group>
            ),
          )}
          {closed > 0 ? (
            <Button type="button" variant="ghost" className="self-start" onClick={() => setShowClosed(!showClosed)}>
              {showClosed ? "Hide closed" : `Show closed (${closed})`}
            </Button>
          ) : null}
        </>
      ) : board.isError ? (
        <Notice variant="error">{board.error.message || "Could not load the tasks."}</Notice>
      ) : (
        <DelayedSpinner label="Loading the tasks" className="m-6" />
      )}
      <ConfirmDialog
        open={deleteFor !== null}
        onOpenChange={(open) => !open && setDeleteFor(null)}
        title="Delete this task?"
        description={<span className="block">{deleteFor ? `"${deleteFor.title}" is removed from the board. The Mono can no longer see it.` : null}</span>}
        confirmLabel="Delete"
        destructive
        busy={update.isPending}
        onConfirm={() => {
          const target = deleteFor;
          setDeleteFor(null);
          if (target) void send(target.id, { action: "delete" });
        }}
      />
    </MonoPage>
  );
}
