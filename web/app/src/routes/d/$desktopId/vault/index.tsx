// The shared vault /d/:desktopId/vault: one for the whole app, used by every Mono.
import { createFileRoute } from "@tanstack/react-router";
import { VaultScreen } from "@/features/vault/VaultScreen";
import { WorkspaceFrame } from "@/features/sessions/WorkspaceFrame";

export const Route = createFileRoute("/d/$desktopId/vault/")({
  component: Page,
});

function Page() {
  const { desktopId } = Route.useParams();
  return (
    <WorkspaceFrame desktopId={desktopId} title="Vault" subtitle="Secrets every Mono can use" testId="vault-page" narrow>
      <VaultScreen key={desktopId} desktopId={desktopId} />
    </WorkspaceFrame>
  );
}
