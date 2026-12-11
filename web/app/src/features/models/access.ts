// Ported from mobile/src/features/models/access.ts (the closer source) with the labels and hints
// of src/features/sessions/model/session.ts. `full-access` is NOT a choice: the desktop may
// report it, the web only shows it (see FULL_ACCESS_DISPLAY) and never sends it.
import type { RuntimeMode, SendableRuntimeMode } from "@monoptah/protocol";

export interface AccessMode {
  id: SendableRuntimeMode;
  label: string;
  hint: string;
  icon: "lock" | "edit" | "sparkle";
}

/** The modes this browser may offer and send, in picker order. */
export const ACCESS_MODES: readonly AccessMode[] = [
  { id: "supervised", label: "Supervised", hint: "Ask before commands and file changes.", icon: "lock" },
  { id: "auto-accept-edits", label: "Auto-accept edits", hint: "Auto-approve edits, ask before other actions.", icon: "edit" },
  { id: "auto", label: "Auto", hint: "An AI reviewer can approve or deny actions.", icon: "sparkle" },
];

export const DEFAULT_ACCESS: SendableRuntimeMode = "supervised";

/** What a session running with the reported `full-access` shows: read only, set on the desktop. */
export const FULL_ACCESS_DISPLAY = {
  label: "Full access",
  note: "Full access (set on desktop)",
  hint: "This browser cannot turn full access on or off.",
} as const;

/** Full access as a choice: only on a Mono's own chat, after a warning and a passkey (capability `monoFullAccess`). */
export const FULL_ACCESS_CHOICE = {
  label: "Full access",
  hint: "Runs every command and file change without asking. Needs your passkey.",
} as const;

/** The warning shown before a Mono's chat is set to Full access from this browser. */
export const FULL_ACCESS_WARNING =
  "With Full access this Mono and the sessions it runs act without asking first: any command, any file change, network access. A prompt injection in something it reads could make it do harm. Turn it on only for a Mono you trust, and lower it when you are done. The computer shows a notice and records the change.";

/**
 * Shown under the modes this browser may pick. Full access is deliberately not one of them: the desktop refuses
 * it from every remote device, whatever its permission (`remote_access` in mobile_host.rs, H-03).
 */
export const FULL_ACCESS_OFFER_NOTE = "Full access can be set on the computer.";

export function isFullAccess(mode: RuntimeMode | string | undefined): boolean {
  return mode === "full-access";
}

/** The sendable mode for a reported mode, or null when there is none (full access, unknown). */
export function sendableAccess(mode: RuntimeMode | string | undefined): SendableRuntimeMode | null {
  return ACCESS_MODES.find((item) => item.id === mode)?.id ?? null;
}

export function accessMode(id: RuntimeMode | string | undefined): AccessMode {
  return ACCESS_MODES.find((mode) => mode.id === id) ?? ACCESS_MODES[0]!;
}

