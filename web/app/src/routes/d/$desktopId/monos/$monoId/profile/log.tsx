// `/d/:desktopId/monos/:monoId/profile/log`: the Mono's action log (its audit trail), read only.
import { createFileRoute } from "@tanstack/react-router";
import { MonoActionLogScreen } from "@/features/monos/MonoActionLogScreen";

export const Route = createFileRoute("/d/$desktopId/monos/$monoId/profile/log")({
  component: Page,
});

function Page() {
  const { desktopId, monoId } = Route.useParams();
  return <MonoActionLogScreen key={`${desktopId}/${monoId}`} desktopId={desktopId} monoId={monoId} />;
}
