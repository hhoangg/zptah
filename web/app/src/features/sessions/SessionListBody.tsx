// The body of a session list: the optional tools row, search with the filter, the virtualized sessions and the
// now-working pill. Without a `projectId` it is the list of every project (the workspace home), whose filter menu has the
// Project section (All by default); with one it is that project's page (`ProjectScreen`) and the project is fixed.
import { useState, type ReactNode } from "react";
import { useCatalog } from "@/data";
import { Input } from "@/ui/input";
import { NowWorking } from "./NowWorking";
import { useSessionActivity } from "./activityStore";
import { SessionFilterMenu } from "./SessionFilterMenu";
import { SessionsList, useProjectSessions } from "./SessionsList";
import { harnessesInSessions } from "./sessionFilters";
import { useSessionFilter } from "./sessionListFilter";
import { useReadOnly } from "./WorkspaceFrame";
import { SEARCH_DEBOUNCE_MS, useDebouncedValue } from "./useSessionPages";

/** `tools`: icon buttons on their own right-aligned row above the search row (the project page below 640px). */
export function SessionListBody({ desktopId, projectId, tools = null }: { desktopId: string; projectId?: string; tools?: ReactNode }) {
  const readOnly = useReadOnly();
  const catalog = useCatalog();
  // The Project filter of the list of every project. It is not kept: a list always opens on All.
  const [chosen, setChosen] = useState<string | null>(null);
  const scope = projectId ?? chosen;
  const [text, setText] = useState("");
  const query = useDebouncedValue(text, SEARCH_DEBOUNCE_MS);
  const [filter, updateFilter] = useSessionFilter();
  const sessions = useProjectSessions(scope, query, null);
  const activity = useSessionActivity(scope);
  const hasPill = activity.working.length + activity.finished.length > 0;

  return (
    <div className="flex min-h-full min-w-0 flex-col">
      {tools ? <div className="flex flex-wrap justify-end gap-x-2">{tools}</div> : null}
      <div className="flex items-center gap-2 pb-3">
        <Input type="search" aria-label="Search sessions" placeholder="Search sessions" autoComplete="off" value={text} onChange={(event) => setText(event.target.value)} />
        <SessionFilterMenu value={filter} onChange={updateFilter} harnesses={harnessesInSessions(sessions.sessions)}
          projects={projectId === undefined ? catalog.data?.projects : undefined}
          project={chosen}
          onProject={setChosen}
        />
      </div>
      {/* Below 1024px the list ends above the home indicator; with the now-working pill after it, the pill carries the
          inset instead. From 1024px the session-list pane has its own bottom padding. */}
      <div className={hasPill ? "pb-4 min-[64rem]:pb-0" : "pb-[calc(var(--app-bottom-inset)+1rem)] min-[64rem]:pb-0"}>
        <SessionsList desktopId={desktopId} data={sessions} filter={filter} worktree={null} readOnly={readOnly} />
      </div>
      <NowWorking desktopId={desktopId} projectId={scope} readOnly={readOnly} />
    </div>
  );
}
