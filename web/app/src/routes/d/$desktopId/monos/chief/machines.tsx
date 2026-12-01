// `/d/:desktopId/monos/chief/machines`: the Chief's read-only list of the owner's other machines.
import { createFileRoute } from "@tanstack/react-router";
import { MachinesScreen } from "@/features/chief/MachinesScreen";

export const Route = createFileRoute("/d/$desktopId/monos/chief/machines")({
  component: Page,
});

function Page() {
  const { desktopId } = Route.useParams();
  return <MachinesScreen key={desktopId} desktopId={desktopId} />;
}
