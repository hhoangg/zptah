// The context meter of an open session, wired to the link: `session.configure` for the 400K / 1M choice, the `compact`
// command of the `/` menu for Compact now (so the desktop's own reasons for refusing show here too) and `sessions.handoff`
// for New session with summary, which opens the session it made. It shows nothing while the desktop has no usage to report.
import { useState } from "react";
import { useNavigate } from "@tanstack/react-router";
import type { CompactWindow, SessionCard } from "@monoptah/protocol";
import { useLinkMutation } from "@/data";
import { isCloudSession, useRefreshSessions } from "@/features/sessions/SessionActionDialogs";
import { toast } from "@/ui/sonner";
import { compactBlockedReason, contextMeter, isMonoConversation } from "./contextMeter";
import { ContextMeterMenu, type MeterAction } from "./ContextMeterMenu";
import type { SlashController } from "./slash/useSlashController";

export interface SessionContextMeterProps {
  desktopId: string;
  sessionId: string;
  session: SessionCard | undefined;
  busy: boolean;
  readOnly: boolean;
  offline: boolean;
  /** The `/` menu of the session: Compact now is its `compact` row. `null` on a desktop without slash commands. */
  slash: SlashController | null;
}

const READ_ONLY_REASON = "Ask for control to do this.";
const OFFLINE_REASON = "Reconnect to the desktop to do this.";

function messageOf(reason: unknown, fallback: string): string {
  return reason instanceof Error && reason.message ? reason.message : fallback;
}

export function SessionContextMeter({ desktopId, sessionId, session, busy, readOnly, offline, slash }: SessionContextMeterProps) {
  const navigate = useNavigate();
  const refreshCatalog = useRefreshSessions(desktopId);
  const configure = useLinkMutation("session.configure");
  const handoff = useLinkMutation("sessions.handoff");
  const [pending, setPending] = useState<MeterAction | null>(null);
  const meter = contextMeter(session);
  if (!meter) return null;

  const row = slash?.commands.find((command) => command.id === "compact");
  const compactReason = compactBlockedReason({ readOnly, offline, busy, supported: slash !== null, row });
  const handoffReason = readOnly
    ? READ_ONLY_REASON
    : offline
      ? OFFLINE_REASON
      : busy
        ? "Wait for the current turn to finish."
        : session && isCloudSession(session)
          ? "A cloud session cannot be handed off from here. Do it on the desktop."
          : null;

  const run = async (action: MeterAction, work: () => Promise<void>, failure: string) => {
    if (pending) return;
    setPending(action);
    try {
      await work();
    } catch (reason) {
      toast(messageOf(reason, failure));
    } finally {
      setPending(null);
    }
  };

  return (
    <ContextMeterMenu
      meter={meter}
      compactReason={compactReason}
      handoffReason={handoffReason}
      showHandoff={!isMonoConversation(sessionId, session)}
      windowReason={readOnly ? READ_ONLY_REASON : offline ? OFFLINE_REASON : null}
      pending={pending}
      onOpenChange={(open) => {
        if (open) slash?.refresh();
      }}
      onCompact={() => {
        if (!row || !slash) return;
        void run(
          "compact",
          async () => {
            await slash.choose(row);
            toast("Compacting the context. The meter updates when it is done.");
            refreshCatalog();
          },
          "Could not compact the context.",
        );
      }}
      onHandoff={() =>
        void run(
          "handoff",
          async () => {
            const made = await handoff.mutateAsync({ conversationId: sessionId });
            refreshCatalog();
            await navigate({ to: "/d/$desktopId/s/$sessionId", params: { desktopId, sessionId: made.sessionId } });
          },
          "Could not start a new session.",
        )
      }
      onPickWindow={(next: CompactWindow) =>
        void run(
          "window",
          async () => {
            await configure.mutateAsync({ conversationId: sessionId, compactWindow: next });
            refreshCatalog();
          },
          "Could not change the compact window.",
        )
      }
    />
  );
}
