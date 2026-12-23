// The Vault entry of the workspace drawer, for a device with Control (every vault call needs it).
import { Link } from "@tanstack/react-router";
import { useReadOnly } from "@/features/sessions/WorkspaceFrame";
import { Icon } from "@/ui/Icon";

export function VaultNavItem({ desktopId, onNavigate }: { desktopId: string; onNavigate?: () => void }) {
  const readOnly = useReadOnly();
  if (readOnly) return null;
  return (
    <Link to="/d/$desktopId/vault" params={{ desktopId }} onClick={onNavigate} className="flex min-h-11 items-center gap-3 rounded-row px-2.5 text-row hover:bg-content-a04 [&.active]:bg-selection">
      <Icon name="key" size={20} />
      <span className="min-w-0 truncate">Vault</span>
    </Link>
  );
}
