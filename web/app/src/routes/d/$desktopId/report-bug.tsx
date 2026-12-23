// Report a bug /d/:desktopId/report-bug: a redacted report to GitHub or to one of this desktop's Monos.
import { createFileRoute } from "@tanstack/react-router";
import { BugReportScreen } from "@/features/bugReport/BugReportScreen";
import { WorkspaceFrame } from "@/features/sessions/WorkspaceFrame";

export const Route = createFileRoute("/d/$desktopId/report-bug")({
  component: Page,
});

function Page() {
  const { desktopId } = Route.useParams();
  return (
    <WorkspaceFrame desktopId={desktopId} title="Report a bug" subtitle="Send what went wrong to GitHub or to a Mono" testId="report-bug-screen" narrow>
      <BugReportScreen key={desktopId} desktopId={desktopId} />
    </WorkspaceFrame>
  );
}
