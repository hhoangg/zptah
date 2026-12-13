// Compact now for a Mono's chat. The desktop first asks the Mono to save its CHECKPOINT.md, then compacts, so this
// only sends `commands.run compact` and shows the step the desktop reports (`compactPhase` of the Mono's card).
import { useLinkMutation } from "@/data";
import { toast } from "@/ui/sonner";

/** The words of each step, as the desktop's own chat shows them. */
export const COMPACT_PHASES: Record<string, string> = {
  checkpoint: "Saving checkpoint…",
  compacting: "Compacting…",
};

export interface MonoCompactProps {
  conversationId: string;
  /** `compactPhase` of the Mono's catalog card. */
  phase: string | undefined;
  busy: boolean;
  readOnly: boolean;
  offline: boolean;
}

export function MonoCompact({ conversationId, phase, busy, readOnly, offline }: MonoCompactProps) {
  const run = useLinkMutation("commands.run");
  const step = phase ? (COMPACT_PHASES[phase] ?? "Compacting…") : null;
  const reason = readOnly ? "Ask for control to do this." : offline ? "Reconnect to the desktop to do this." : busy ? "Wait for the current turn to finish." : null;
  if (readOnly && !step) return null;
  return (
    <div className="flex items-center gap-3 px-4 pb-2" data-testid="mono-compact">
      {step ? (
        <span role="status" className="text-meta text-muted-text" data-testid="mono-compact-phase">
          {step}
        </span>
      ) : (
        <button
          type="button"
          className="text-meta text-muted-text underline-offset-2 hover:underline disabled:opacity-50 disabled:no-underline"
          disabled={reason !== null || run.isPending}
          {...(reason ? { title: reason } : {})}
          onClick={() => {
            run.mutateAsync({ conversationId, command: "compact" }).catch((error: unknown) => {
              toast(error instanceof Error && error.message ? error.message : "Compacting could not start");
            });
          }}
        >
          Compact now
        </button>
      )}
    </div>
  );
}
