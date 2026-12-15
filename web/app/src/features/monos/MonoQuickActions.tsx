// A Mono's actions in its profile (`quickActions` of `mono.profile`): one-click buttons the user defined on the desktop.
// Running one (`mono.runAction`, control) sends its prompt to the Mono's chat as the user's message; its task category
// caps how far the Mono goes on its own during that turn. A read-only device sees them but cannot run them.
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { useLinkMutation } from "@/data";
import { useReadOnly } from "@/features/sessions/WorkspaceFrame";
import { Button } from "@/ui/button";
import { Icon } from "@/ui/Icon";
import { Notice } from "@/ui/Notice";
import { Group } from "./MonoPage";
import type { MonoQuickActionRow } from "./profile";

function failure(error: unknown): string {
  return error instanceof Error && error.message ? error.message : "Could not run the action.";
}

export function MonoQuickActions({ desktopId, monoId, actions }: { desktopId: string; monoId: string; actions: MonoQuickActionRow[] }) {
  const run = useLinkMutation("mono.runAction");
  const readOnly = useReadOnly();
  const [sent, setSent] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  if (!actions.length) return null;

  const start = async (action: MonoQuickActionRow) => {
    setError(null);
    setSent(null);
    try {
      await run.mutateAsync({ monoId, actionId: action.id });
      setSent(action.name);
    } catch (reason) {
      setError(failure(reason));
    }
  };

  return (
    <Group title="Actions">
      <ul data-testid="mono-quick-actions">
        {actions.map((action) => (
          <li key={action.id} className="flex min-h-12 items-center gap-3 px-2">
            <div className="flex min-w-0 flex-1 flex-col">
              <span className="truncate text-row">{action.name}</span>
              <span className="truncate text-meta text-muted-text">
                {action.unavailable ?? (action.category ? `${action.category} · ${action.levelLabel ?? ""}` : action.prompt)}
              </span>
            </div>
            {readOnly ? null : (
              <Button
                type="button"
                variant="outline"
                size="sm"
                aria-label={`Run ${action.name}`}
                data-testid={`mono-quick-action-${action.id}`}
                disabled={run.isPending || action.unavailable !== null}
                onClick={() => void start(action)}
              >
                <Icon name="send" size={16} />
                Run
              </Button>
            )}
          </li>
        ))}
      </ul>
      {sent ? (
        <p className="flex items-center gap-2 px-2 py-2 text-small text-muted-text" role="status">
          Sent "{sent}" to the chat.
          <Link to="/d/$desktopId/monos/$monoId" params={{ desktopId, monoId }} className="underline">
            Open chat
          </Link>
        </p>
      ) : null}
      {error ? <Notice variant="error">{error}</Notice> : null}
    </Group>
  );
}
