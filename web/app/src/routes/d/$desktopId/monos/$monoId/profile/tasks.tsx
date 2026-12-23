// `/d/:desktopId/monos/:monoId/profile/tasks`: the Mono's task board (Mono tasks), apart from Today.
import { createFileRoute } from "@tanstack/react-router";
import { MonoTasksScreen } from "@/features/monos/MonoTasksScreen";

export const Route = createFileRoute("/d/$desktopId/monos/$monoId/profile/tasks")({
  component: Page,
});

function Page() {
  const { desktopId, monoId } = Route.useParams();
  return <MonoTasksScreen key={`${desktopId}/${monoId}`} desktopId={desktopId} monoId={monoId} />;
}
