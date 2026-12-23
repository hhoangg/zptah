// Full access for a Mono's own chat from the web (capability `monoFullAccess`), security.md "Mono browser setup".
// No desktop opt-in: the user confirms the warning, then a passkey re-auth mints a single-use ticket for this Mono at the
// Worker, and only then is `session.configure` sent with `runtimeMode: full-access`. The desktop checks the ticket,
// applies it to this Mono's chat only, records it and shows a notice. Lowering is the ordinary access picker.
import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useLinkMutation } from "@/data";
import { isApiError } from "@/features/accounts/api";
import { ReauthCancelledError } from "@/features/accounts/queries";
import { requestMonoBrowserTicket } from "@/features/desktops/api";
import { useThisDevice } from "@/features/desktops/thisDevice";
import { FULL_ACCESS_WARNING } from "@/features/models/access";
import { useCapability } from "@/version";
import { ConfirmDialog } from "@/ui/ConfirmDialog";

function failure(error: unknown): string {
  if (error instanceof ReauthCancelledError) return "Passkey confirmation was cancelled. Try again to retry.";
  if (isApiError(error, "rate_limited")) return "Too many attempts. Wait a few minutes and try again.";
  const code = (error as { code?: unknown } | null)?.code;
  if (code === "fresh_required") return "Confirm with your passkey and try again.";
  if (code === "not_selected") return "This device cannot change this Mono.";
  return error instanceof Error && error.message ? error.message : "Could not turn on Full access.";
}

/**
 * The Full access offer of a Mono's access menu: `offer` opens the warning (undefined while this device may not, so the
 * menu shows no such choice), `dialog` is the warning to render.
 */
export function useMonoFullAccess(desktopId: string, monoId: string, onError: (message: string) => void) {
  const capable = useCapability("monoFullAccess");
  const device = useThisDevice();
  const configure = useLinkMutation("session.configure");
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);

  const confirm = async () => {
    setBusy(true);
    try {
      if (!device?.deviceId) throw new Error("This browser is not registered with your account yet.");
      const ticket = await requestMonoBrowserTicket(desktopId, device.deviceId, monoId);
      await configure.mutateAsync({ conversationId: `mono:${monoId}`, runtimeMode: "full-access", confirmFullAccess: true, ticket });
      setOpen(false);
    } catch (reason) {
      setOpen(false);
      onError(failure(reason));
    } finally {
      setBusy(false);
      void queryClient.invalidateQueries({ queryKey: ["link", desktopId, "models.list"] });
    }
  };

  const dialog = (
    <ConfirmDialog
      open={open}
      onOpenChange={setOpen}
      title="Turn on Full access?"
      description={<span className="block">{FULL_ACCESS_WARNING}</span>}
      confirmLabel="Turn on Full access"
      destructive
      busy={busy}
      onConfirm={() => void confirm()}
    />
  );
  return { offer: capable ? () => setOpen(true) : undefined, dialog };
}
