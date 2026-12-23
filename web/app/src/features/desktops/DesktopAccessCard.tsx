// The "Access" card of the desktop settings page: the devices that asked to reach this desktop with their
// permission ("lower now", "request raise"), revoke access, and the way to add another device.
// Permission lowering is applied by the desktop at once; raising needs a confirmation on the desktop (R-15).
// The server never writes `permission`, so the card only shows what the desktop reported and what was requested.
import { Link } from "@tanstack/react-router";
import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { isApiError } from "@/features/accounts/api";
import { DesktopLinkError, type DesktopLink } from "@/features/settings/desktopLink";
import { QueryBoundary } from "@/features/settings/QueryBoundary";
import { useAction } from "@/features/settings/useAction";
import { formatRelative } from "@/features/settings/format";
import { cn } from "@/lib/utils";
import { displayFingerprint } from "@/link/fingerprint";
import { Badge } from "@/ui/badge";
import { Button, buttonVariants } from "@/ui/button";
import { ConfirmDialog } from "@/ui/ConfirmDialog";
import { Notice } from "@/ui/Notice";
import { SETTINGS_ANCHOR, SETTINGS_DIVIDER_PLAIN, SettingsCard } from "@/ui/SettingsCard";
import { desktopKeys, requestApproveTicket, revokeGrant, setRequestedPermission, useDesktopGrants, type Grant } from "./api";
import { DESKTOP_CONFIRM_PATH, grantStateLabel, permissionLabel, safeName } from "./format";
import { desktopErrorMessage, Fingerprint } from "./parts";
import { useThisDevice } from "./thisDevice";

/**
 * What a failed confirm or deny says. A passkey the user closed is a soft notice handled by `useAction`. Nothing here echoes
 * a server or desktop message: both are untrusted text.
 */
function decisionError(error: unknown): string | null {
  if (isApiError(error, "rate_limited")) return "Too many attempts. Wait a few minutes and try again.";
  if (isApiError(error, "forbidden")) return "This browser is not confirmed on this desktop, so it cannot decide on other devices.";
  if (isApiError(error, "not_found")) return "That device is no longer waiting. Reload the list to see where it stands.";
  if (error instanceof DesktopLinkError) {
    switch (error.code) {
      case "unsupported":
        return "This desktop is too old to confirm devices from here. Update zptah on it, or confirm on the desktop.";
      case "desktop_offline":
        return "The desktop is offline. Try again when it is online.";
      case "fresh_required":
        return "The desktop could not check your passkey. Try again and confirm with your passkey when asked.";
      case "forbidden":
      case "not_found":
        return "The desktop did not take that decision: the device may already be decided, or not listed there yet. Reload the list and try again.";
    }
  }
  return null;
}

export function DesktopAccessCard({ desktopId, name, link }: { desktopId: string; name: string; link: DesktopLink | null }) {
  const grants = useDesktopGrants(desktopId);
  const thisDevice = useThisDevice();
  return (
    <SettingsCard
      id="desktop-access"
      className={SETTINGS_ANCHOR}
      title="Access"
      footnote="Lowering to read only applies at once. Raising to control needs a confirmation on the desktop. A new device is confirmed read only."
    >
      <QueryBoundary query={grants} label="devices">
        {(data) =>
          data.grants.length === 0 ? (
            <p className="px-1.5 py-3 text-small text-muted-text">No device has asked to reach this desktop yet.</p>
          ) : (
            <GrantList desktopId={desktopId} desktopName={name} grants={data.grants} thisDeviceId={thisDevice?.deviceId ?? null} link={link} />
          )
        }
      </QueryBoundary>
      <AddDeviceBlock />
    </SettingsCard>
  );
}

function GrantList({ desktopId, desktopName, grants, thisDeviceId, link }: { desktopId: string; desktopName: string; grants: Grant[]; thisDeviceId: string | null; link: DesktopLink | null }) {
  const queryClient = useQueryClient();
  const action = useAction(desktopErrorMessage);
  const revoke = useAction(desktopErrorMessage);
  const [busyDevice, setBusyDevice] = useState<string | null>(null);
  const [target, setTarget] = useState<Grant | null>(null);
  const decide = useAction(decisionError);
  const [deciding, setDeciding] = useState<{ grant: Grant; decision: "confirm" | "deny" } | null>(null);
  // A device that is confirmed here may decide on the others, over its live link to the desktop, which spends the ticket.
  const canDecide = link !== null && thisDeviceId !== null && grants.some((grant) => grant.deviceId === thisDeviceId && grant.state === "confirmed");
  const ordered = [...grants].sort(
    (a, b) => Number(b.state === "pending") - Number(a.state === "pending") || Number(b.deviceId === thisDeviceId) - Number(a.deviceId === thisDeviceId) || Number(a.state === "revoked") - Number(b.state === "revoked") || b.updatedAt - a.updatedAt,
  );

  async function change(grant: Grant, permission: "read" | "control") {
    setBusyDevice(grant.deviceId);
    await action.run(() => setRequestedPermission(queryClient, desktopId, grant.deviceId, permission));
    setBusyDevice(null);
  }

  async function confirmRevoke() {
    if (!target) return;
    const ok = await revoke.run(() => revokeGrant(queryClient, desktopId, target.deviceId));
    if (ok) setTarget(null);
  }

  async function confirmDecision() {
    if (!deciding || !link || !thisDeviceId) return;
    const { grant, decision } = deciding;
    const ok = await decide.run(async () => {
      // `confirm` opens the passkey prompt first; `deny` needs only the session. Each try asks for a new ticket.
      const ticket = await requestApproveTicket(desktopId, thisDeviceId, grant.deviceId, decision);
      await link.call(decision === "confirm" ? "device.confirm" : "device.deny", { deviceId: grant.deviceId, ticket });
      await Promise.all([queryClient.invalidateQueries({ queryKey: desktopKeys.grants(desktopId) }), queryClient.invalidateQueries({ queryKey: desktopKeys.list, exact: true })]);
    });
    if (ok) setDeciding(null);
  }

  const decidingName = deciding ? safeName(deciding.grant.deviceName, "this device") : "";
  const targetName = target ? safeName(target.deviceName, "this device") : "";
  const targetFingerprint = target ? displayFingerprint(target.fingerprint) : "";

  const waiting = grants.filter((grant) => grant.state === "pending").length;

  return (
    <>
      {waiting > 0 ? (
        <Notice variant="info" title={waiting === 1 ? "1 device waits for your confirmation" : `${waiting} devices wait for your confirmation`} className="mx-1.5 mb-2">
          {canDecide
            ? `Confirm or deny each one below. Confirming asks for your passkey and gives the device read only access. You can also decide on ${desktopName} itself: ${DESKTOP_CONFIRM_PATH}.`
            : `Confirm it on ${desktopName} itself: open zptah there and go to ${DESKTOP_CONFIRM_PATH}, then compare the fingerprint with the one below. A device that is already confirmed here can also confirm it, with your passkey, once this browser is connected to the desktop.`}
        </Notice>
      ) : null}
      <ul className="m-0 list-none p-0">
        {ordered.map((grant) => (
          <GrantRow
            key={grant.deviceId}
            desktopName={desktopName}
            canDecide={canDecide && grant.state === "pending" && grant.deviceId !== thisDeviceId}
            onDecide={(decision) => {
              decide.reset();
              setDeciding({ grant, decision });
            }}
            grant={grant}
            isThis={grant.deviceId === thisDeviceId}
            busy={busyDevice === grant.deviceId}
            onChange={(permission) => void change(grant, permission)}
            onRevoke={() => {
              revoke.reset();
              setTarget(grant);
            }}
          />
        ))}
      </ul>
      {action.error ? <Notice variant="error" className="mx-1.5 mb-2">{action.error}</Notice> : null}
      <ConfirmDialog
        open={deciding !== null}
        onOpenChange={(open) => {
          if (!open) setDeciding(null);
        }}
        title={deciding?.decision === "deny" ? `Deny ${decidingName}?` : `Confirm ${decidingName}?`}
        description={
          <>
            {deciding?.decision === "deny"
              ? `${decidingName} will be refused access to ${desktopName}. It can ask again only after you forget the device.`
              : `${decidingName} will get read only access to ${desktopName}, for the same projects this device sees. You will confirm with your passkey. ${desktopName} stays in charge and you can revoke the device there at any time.`}
            <span className="mt-2 block text-meta">Device fingerprint: {deciding ? displayFingerprint(deciding.grant.fingerprint) : ""}</span>
            <span className="block text-meta">Only continue if this fingerprint matches the one the new browser shows.</span>
          </>
        }
        confirmLabel={deciding?.decision === "deny" ? "Deny device" : "Confirm with passkey"}
        destructive={deciding?.decision === "deny"}
        busy={decide.busy}
        error={decide.error}
        notice={decide.notice}
        onConfirm={() => void confirmDecision()}
      />
      <ConfirmDialog
        open={target !== null}
        onOpenChange={(open) => {
          if (!open) setTarget(null);
        }}
        title={`Revoke access for ${targetName}?`}
        description={
          <>
            {targetName} will no longer be able to reach {desktopName}. It can ask for access again only after you forget the device.
            <span className="mt-2 block text-meta">Device fingerprint: {targetFingerprint}</span>
          </>
        }
        confirmLabel="Revoke access"
        destructive
        busy={revoke.busy}
        error={revoke.error}
        notice={revoke.notice}
        onConfirm={() => void confirmRevoke()}
      />
    </>
  );
}

function GrantRow({ desktopName, canDecide, onDecide, grant, isThis, busy, onChange, onRevoke }: { desktopName: string; canDecide: boolean; onDecide: (decision: "confirm" | "deny") => void; grant: Grant; isThis: boolean; busy: boolean; onChange: (permission: "read" | "control") => void; onRevoke: () => void }) {
  const name = safeName(grant.deviceName, "Unnamed device");
  const revoked = grant.state === "revoked";
  const requested = grant.requestedPermission;
  const waiting = requested !== null && requested !== grant.permission;
  const canLower = grant.state === "confirmed" && grant.permission === "control" && !(waiting && requested === "read");
  const canRaise = grant.state === "confirmed" && grant.permission === "read" && !(waiting && requested === "control");

  return (
    <li className={cn("relative flex flex-wrap items-center gap-x-3 gap-y-2 rounded-row px-1.5 py-2", SETTINGS_DIVIDER_PLAIN)}>
      <div className="min-w-0 flex-[1_1_14rem] wrap-anywhere">
        <span className="flex flex-wrap items-center gap-x-2 gap-y-1 text-row text-content">
          <span className="min-w-0 wrap-anywhere">{name}</span>
          <span className="inline-flex flex-wrap items-center gap-1.5">
            {isThis ? <Badge variant="outline">This device</Badge> : null}
            <Badge variant={revoked ? "destructive" : grant.state === "pending" ? "outline" : "default"}>{grantStateLabel(grant.state)}</Badge>
          </span>
        </span>
        <Fingerprint hex={grant.fingerprint} className="block" />
        {revoked ? null : (
          <span className="block text-meta text-muted-text">
            {grant.state === "pending"
              ? `Asked ${formatRelative(grant.updatedAt)}. Confirm on ${desktopName}: ${DESKTOP_CONFIRM_PATH}`
              : `Permission: ${permissionLabel(grant.permission)}`}
            {grant.confirmedAt !== null ? `, confirmed ${formatRelative(grant.confirmedAt)}` : ""}
          </span>
        )}
        {waiting && requested ? (
          <span className="block text-meta text-caution">
            {requested === "control" ? "Requested: Control, confirm on the desktop." : "Requested: Read only, being applied by the desktop."}
          </span>
        ) : null}
      </div>
      {canDecide ? (
        <div className="flex flex-wrap gap-2">
          <Button type="button" size="sm" aria-label={`Confirm ${name}`} onClick={() => onDecide("confirm")}>
            Confirm
          </Button>
          <Button type="button" variant="outline" size="sm" className="text-deletions" aria-label={`Deny ${name}`} onClick={() => onDecide("deny")}>
            Deny
          </Button>
        </div>
      ) : null}
      {revoked ? null : (
        <div className="flex flex-wrap gap-2">
          {canLower ? (
            <Button type="button" variant="outline" size="sm" disabled={busy} aria-label={`Lower ${name} to read only`} onClick={() => onChange("read")}>
              Lower to read only
            </Button>
          ) : null}
          {canRaise ? (
            <Button type="button" variant="outline" size="sm" disabled={busy} aria-label={`Request control for ${name}`} onClick={() => onChange("control")}>
              Request control
            </Button>
          ) : null}
          <Button type="button" variant="outline" size="sm" className={cn("text-deletions")} aria-label={`Revoke access for ${name}`} onClick={onRevoke}>
            Revoke access
          </Button>
        </div>
      )}
    </li>
  );
}

/** The target is the install page: it explains how to open the web app on another device. */
function AddDeviceBlock() {
  return (
    <div className={cn("relative flex flex-col gap-2 px-1.5 py-3", SETTINGS_DIVIDER_PLAIN)}>
      <span className="text-row text-content">Add another device</span>
      <p className="m-0 text-meta text-muted-text">
        Open this web app on the other device, sign in with your passkey and open this desktop. It then asks for confirmation on the desktop.
      </p>
      <Link to="/settings/install" className={cn(buttonVariants({ variant: "outline" }), "w-full sm:w-auto sm:self-start")}>
        Open the install guide
      </Link>
    </div>
  );
}
