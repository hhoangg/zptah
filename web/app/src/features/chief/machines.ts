// The Chief's read-only view of the owner's other machines (`chief.machines`). The primary desktop answers from its own
// cache: nothing here talks to the other machines, and every age says how old what it shows is. All text comes from
// another machine and is untrusted: it is rendered as plain text only (React escapes it; no markdown, no HTML).
import type { ChiefMachine } from "@monoptah/protocol";
import { useLinkQuery } from "@/data";
import type { LinkRequestError } from "@/link";

/** How often the page asks the primary again while it is open (the answer is a cache read, so this is cheap). */
export const MACHINES_REFRESH_MS = 30_000;

/** The one line shown under the list: commands to other machines are never sent from the web. */
export const MACHINES_CONFIRM_NOTE = "Commands to other machines are confirmed on the primary desktop.";
export const MACHINES_UNSUPPORTED_NOTE = "This desktop does not list other machines yet";

/** True when the desktop answered "unsupported": an older desktop that does not know `chief.machines`. */
export function isMachinesUnsupported(error: LinkRequestError | null | undefined): boolean {
  return error?.code === "unsupported";
}

/** The query of both the Machines page and the profile's link to it (one cache entry, polled gently). */
export function useChiefMachines() {
  return useLinkQuery(
    "chief.machines",
    {},
    {
      staleTime: MACHINES_REFRESH_MS / 2,
      refetchInterval: (query) => (query.state.error ? false : MACHINES_REFRESH_MS),
    },
  );
}

/** "just now", "3 min ago", "2 h ago", "4 d ago" for an age in milliseconds. */
export function ageText(ageMs: number): string {
  const seconds = Math.max(0, Math.floor(ageMs / 1000));
  if (seconds < 60) return "just now";
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  return `${Math.floor(hours / 24)} d ago`;
}

export type ChipTone = "good" | "neutral" | "warn" | "bad";

/** The state chips of a machine. A state this client does not know reads as Offline, never as Connected. */
export function stateChips(machine: ChiefMachine): { label: string; tone: ChipTone }[] {
  switch (machine.state) {
    case "connected":
      return [
        { label: "Connected", tone: "good" },
        machine.canCommand ? { label: "Can command", tone: "neutral" } : { label: "Read only", tone: "neutral" },
      ];
    case "pending":
      return [{ label: "Pending", tone: "warn" }];
    case "revoked":
      return [{ label: "Revoked", tone: "bad" }];
    default:
      return [{ label: "Offline", tone: "warn" }];
  }
}

/** "Roster as of 3 min ago" or "No roster yet": what the Monos list is based on. */
export function snapshotText(machine: ChiefMachine): string {
  return machine.snapshotAgeMs === undefined ? "No roster yet" : `Monos as of ${ageText(machine.snapshotAgeMs)}`;
}

/** "Sessions as of 3 min ago" or "No sessions read yet". */
export function rowsText(machine: ChiefMachine): string {
  return machine.rowsAgeMs === undefined ? "No sessions read yet" : `Sessions as of ${ageText(machine.rowsAgeMs)}`;
}
