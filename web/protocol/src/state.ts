// The `state` message: first encrypted message from the desktop on a channel,
// re-sent on a permission, selection or capability change
// (architecture.md 3.3 step 4, 5.5).
import "./zod-config.ts";
import { z } from "zod";

/** Capability names a desktop advertises today. Unknown names are accepted (the web ignores them). */
export const KNOWN_CAPABILITIES = [
  "approvals",
  "cloud",
  "cloudStart",
  "cloudMove",
  "gitPush",
  "monoTools",
  "monoFiles",
  "mentionedFiles",
  "mentionedFiles2",
  "fileTransfer",
  /** A real shell on the desktop: advertised only to a Control device the user allowed in "Allow web terminal". */
  "terminal",
  /** The `/` menu of a session composer: `commands.list` and `commands.run`. */
  "slashCommands",
  /** The desktop sends resolved Mono emoji picks on Mono transcript text items and answers `mono.emoji`. */
  "monoEmoji",
  /** The desktop accepts `mono.reset` from a web device: advertised only to Control devices. */
  "monoReset",
  /** The desktop accepts `mono.delete` with a passkey ticket of its own: advertised only to Control devices. */
  "monoDelete",
  /** The desktop answers `mono.browserSettings` and accepts a lowering `mono.browserUpdate`: Control devices. */
  "monoBrowser",
  /** A Control device may raise a Mono's browser (on, profile, higher level, sites), each time with a passkey ticket. */
  "monoBrowserSetup",
  /** `mono.browserSettings` carries `allowedProfileIds` and `mono.browserUpdate` takes it: a Mono may use several Ardia profiles. */
  "monoBrowserProfiles",
  /** The desktop answers `visual.dispatch`: the controls of an inline visual (tabs, slider, button...) work on the web. */
  "visualControls",
  /** The desktop answers `workflows.list` and `workflows.runs`: the read-only Workflows screen. */
  "workflows",
  /** The desktop answers `host.health`: its CPU, memory and the heavy processes of its sessions. */
  "hostHealth",
  /** A conversation carries `queue` (the messages waiting) and the desktop answers `conversation.waitingEdit`, `waitingRemove` and `waitingSend`. */
  "messageQueue",
  /** User messages carry `files` (names and kinds) and the desktop answers `conversation.attachment`: a small picture. */
  "messageAttachments",
  /** `workspace.list` carries `monoSessions` and `sessions.list` takes `includeMonoSessions`: sessions a Mono started that the sidebar hides. */
  "monoSessions",
  /** The desktop accepts `device.confirm` and `device.deny` from any confirmed web device: it can decide on a device that waits. */
  "deviceApproval",
  /** A Control web device may set a Mono's own chat to Full access: warning confirmed and a passkey ticket each time. */
  "monoFullAccess",
] as const;
export type KnownCapability = (typeof KNOWN_CAPABILITIES)[number];

export const DeviceStateSchema = z.enum(["pending", "confirmed", "revoked"]);
export type DeviceState = z.infer<typeof DeviceStateSchema>;

export const PermissionSchema = z.enum(["read", "control"]);
export type Permission = z.infer<typeof PermissionSchema>;

/**
 * `permission`, `proto`, `capabilities` and `desktop` are optional because the
 * pending and revoked messages of architecture.md 6.3 carry only `state`. A
 * `confirmed` message always carries all of them. Unknown keys are kept.
 */
export const StateMessageSchema = z.looseObject({
  type: z.literal("state"),
  state: DeviceStateSchema,
  permission: PermissionSchema.optional(),
  proto: z.number().int().nonnegative().optional(),
  /** Free-form on purpose: a newer desktop may advertise names this client does not know. */
  capabilities: z.array(z.string()).optional(),
  desktop: z.looseObject({ name: z.string(), version: z.string() }).optional(),
  /** The permission this device asked for and the user denied. Gone once it asks again or its access changes. */
  requestDenied: PermissionSchema.optional(),
});
export type StateMessage = z.infer<typeof StateMessageSchema>;

export function hasCapability(state: Pick<StateMessage, "capabilities">, name: KnownCapability | (string & {})): boolean {
  return state.capabilities?.includes(name) ?? false;
}
