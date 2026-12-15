// The two WS-T screens of W-06: the catalog home of a desktop and the project's sessions list.
import { Link } from "@tanstack/react-router";
import { useCatalog } from "@/data";
import { ProjectBar } from "@/features/layout/ProjectBar";
import { Button } from "@/ui/button";
import { DelayedSpinner } from "@/ui/DelayedSpinner";
import { EmptyState } from "@/ui/EmptyState";
import { Icon } from "@/ui/Icon";
import { useMediaQuery } from "@/ui/useMediaQuery";
import { Notice } from "@/ui/Notice";
import { IconTip } from "@/ui/tooltip";
import { useCatalogUnreadMonos } from "./monoSeen";
import { MonoRow, ProjectRow, accentFor } from "./WorkspaceNav";
import { ProjectMascot } from "./ProjectMascot";
import { NewSessionScreen } from "./NewSessionScreen";
import { SessionListBody } from "./SessionListBody";
import { MonoHome } from "@/features/monos/MonoHome";
import { useMonoPrefs } from "@/features/monos/monoPrefs";
import { WIDE_QUERY, WorkspaceFrame, useReadOnly } from "./WorkspaceFrame";

/** F-14 empty state: nothing is shared with this device yet. */
export function WorkspaceEmpty({ desktopId }: { desktopId: string }) {
  return (
    <EmptyState
      data-testid="workspace-empty"
      icon="folder"
      title="Make yourself at home."
      description="Choose the projects and Monos you want on this device."
      className="min-h-[50dvh] justify-center"
      action={
        <Button asChild size="lg">
          <Link to="/settings/desktops/$id" params={{ id: desktopId }} hash="desktop-projects">
            Choose projects
          </Link>
        </Button>
      }
    />
  );
}

/** `/d/:desktopId`: Monos, projects and the sessions of every project (filter by project, default All). */
export function HomeScreen({ desktopId }: { desktopId: string }) {
  const catalog = useCatalog();
  const unread = useCatalogUnreadMonos(desktopId);
  const data = catalog.data;
  const empty = !!data && data.projects.length === 0 && data.monos.length === 0;
  // F-13: with "Monos only" on, the home is the messaging-style Mono list instead of projects and sessions.
  const monosOnly = useMonoPrefs((state) => state.monosOnly);
  // From 640 px the sidebar lists the projects and Monos; the home repeats them only on a phone.
  const wide = useMediaQuery(WIDE_QUERY);

  return (
    // "route-stub" is kept as the outlet marker used by link/LinkProvider.test.tsx and version/layout.test.tsx (WS-L); rename when their owner switches to a real marker.
    <WorkspaceFrame desktopId={desktopId} title="Workspace" testId="route-stub" narrow hideTitle>
      {monosOnly ? (
        <MonoHome desktopId={desktopId} />
      ) : !data ? (
        catalog.isError ? (
          <div className="flex flex-col items-start gap-3">
            <Notice variant="error" className="w-full">
              Could not load your workspace.
            </Notice>
            <div className="flex flex-wrap items-center gap-2">
              <Button type="button" variant="outline" size="sm" onClick={() => void catalog.refetch()}>
                Try again
              </Button>
              <Button asChild variant="ghost" size="sm">
                <Link to="/settings/desktops">All desktops</Link>
              </Button>
            </div>
          </div>
        ) : (
          <DelayedSpinner label="Loading your workspace" className="m-6" />
        )
      ) : empty ? (
        <WorkspaceEmpty desktopId={desktopId} />
      ) : (
        <div className="flex flex-col gap-6">
          {!wide && data.projects.length > 0 ? (
            <section aria-label="Projects" className="flex flex-col gap-0.5">
              <h2 className="px-2.5 pb-1 text-meta font-medium text-muted-text">Projects</h2>
              {data.projects.map((project) => (
                <ProjectRow key={project.id} desktopId={desktopId} project={project} active={false} />
              ))}
            </section>
          ) : null}
          {data.monos.length > 0 ? (
            <section aria-label="Monos" className="flex flex-col gap-0.5">
              <h2 className="px-2.5 pb-1 text-meta font-medium text-muted-text">Monos</h2>
              {data.monos.map((mono) => (
                <MonoRow key={mono.id} desktopId={desktopId} mono={mono} active={false} unread={unread.has(mono.id)} />
              ))}
            </section>
          ) : null}
          <section aria-label="Sessions" className="flex flex-col">
            <h2 className="px-2.5 pb-1 text-meta font-medium text-muted-text">Sessions</h2>
            <SessionListBody desktopId={desktopId} />
          </section>
        </div>
      )}
    </WorkspaceFrame>
  );
}

/**
 * The two project routes, `/p/:projectId` (the project's sessions) and `/p/:projectId/new` (New session). Each is its own
 * page at every width: the app has one (focused) layout.
 */
export function ProjectRoute({ desktopId, projectId, page }: { desktopId: string; projectId: string; page: "sessions" | "new" }) {
  return page === "new" ? <NewSessionScreen desktopId={desktopId} projectId={projectId} /> : <ProjectScreen desktopId={desktopId} projectId={projectId} />;
}

/** `/d/:desktopId/p/:projectId`: the project's sessions list with search and the now-working pill. */
export function ProjectScreen({ desktopId, projectId }: { desktopId: string; projectId: string }) {
  const catalog = useCatalog();
  const readOnly = useReadOnly();
  const wide = useMediaQuery(WIDE_QUERY);
  const project = catalog.data?.projects.find((candidate) => candidate.id === projectId);
  const missing = !!catalog.data && !project;

  // Icon only: the accessible name and the tooltip (fine pointers) say "New session"; 44 px on touch.
  const newSession = readOnly ? (
    // A disabled button gets no hover: the span carries the tooltip.
    <IconTip label="New session is off: this device is read-only">
      <span className="inline-flex">
        <Button type="button" size="circle" disabled aria-label="New session">
          <Icon name="compose" size={20} />
        </Button>
      </span>
    </IconTip>
  ) : (
    <IconTip label="New session">
      <Button asChild size="circle">
        <Link to="/d/$desktopId/p/$projectId/new" params={{ desktopId, projectId }} aria-label="New session">
          <Icon name="compose" size={20} />
        </Link>
      </Button>
    </IconTip>
  );

  return (
    <WorkspaceFrame
      desktopId={desktopId}
      title={project?.name ?? "Project"}
      subtitle={project?.path}
      leading={project ? <ProjectMascot project={project.path} name={project.mascot} color={accentFor(project.name, project.color)} size={32} active={!!project.busy} className="shrink-0" /> : undefined}
      actions={missing ? null : newSession}
      flush
      compact
    >
      {missing ? (
        <section className="flex flex-col items-start gap-4 py-8">
          <h2 className="text-title font-semibold">This project is not on this device</h2>
          <p className="text-body text-muted-text">It may have been removed from the selection on your desktop.</p>
          <Button asChild variant="outline">
            <Link to="/d/$desktopId" params={{ desktopId }}>
              Back to the workspace
            </Link>
          </Button>
        </section>
      ) : (
        <SessionListBody desktopId={desktopId} projectId={projectId} tools={wide ? null : <ProjectBar variant="inline" />} />
      )}
    </WorkspaceFrame>
  );
}
