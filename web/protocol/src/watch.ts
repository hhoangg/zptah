// Watch frame result fields (crates/monocode-core/src/mobile/watch.rs) plus the
// cloud and approvals fields of architecture.md 6.6. A watch frame is the `result`
// of `{rid, ok: true, result}` after `{rid, ok: true, watching: true}`.
import "./zod-config.ts";
import { z } from "zod";
import { ChiefExtraSchema } from "./chief.ts";
import { QuestionPromptSchema, TurnSchema, UsageLimitSchema } from "./wire.ts";

// --- Cloud (architecture.md 6.6 "Fields") ---

/** `target.kind`: `remote` is new (a session on a monocode-host machine, no cloud binding). */
export const TARGET_KINDS = ["local", "remote", "codespace", "sandbox"] as const;
export const TargetKindSchema = z.enum(TARGET_KINDS);
export type TargetKind = z.infer<typeof TargetKindSchema>;

/** `cloudState` (cloud_sessions.rs:465). `unknown` is shown as "Not connected". */
export const CLOUD_STATES = ["available", "starting", "stopping", "stopped", "unavailable", "unknown"] as const;
export const CloudStateSchema = z.enum(CLOUD_STATES);
export type CloudState = z.infer<typeof CloudStateSchema>;

/** The 9 startup steps (startup.rs:96, 202). */
export const STARTUP_STEP_IDS = [
  "create",
  "provision",
  "buildContainer",
  "blockingCommands",
  "configureCodespace",
  "connect",
  "openProject",
  "claudeSetup",
  "lifecycleCommands",
] as const;
export const StartupStepIdSchema = z.enum(STARTUP_STEP_IDS);
export type StartupStepId = z.infer<typeof StartupStepIdSchema>;

export const STEP_STATUSES = ["pending", "running", "done", "failed", "skipped"] as const;
export const StepStatusSchema = z.enum(STEP_STATUSES);
export type StepStatus = z.infer<typeof StepStatusSchema>;

/** The 7 move steps (move.rs:164-176). */
export const MOVE_STEP_IDS = ["snapshot", "push", "workspace", "upload", "restoreCode", "restoreConversation", "flip"] as const;
export const MoveStepIdSchema = z.enum(MOVE_STEP_IDS);
export type MoveStepId = z.infer<typeof MoveStepIdSchema>;

/** Catalog session card `target`: `instance` is the codespace or sandbox name (metadata only). */
export const SessionTargetSchema = z.looseObject({
  kind: TargetKindSchema,
  instance: z.string().optional(),
  state: CloudStateSchema.optional(),
});
export type SessionTarget = z.infer<typeof SessionTargetSchema>;

/** Catalog session card `startup`: only while the instance starts or its start failed. `error` is sanitized by the desktop. */
export const CatalogStartupSchema = z.looseObject({
  step: StartupStepIdSchema,
  error: z.string().optional(),
});
export type CatalogStartup = z.infer<typeof CatalogStartupSchema>;

export const StartupStepSchema = z.looseObject({
  id: StartupStepIdSchema,
  status: StepStatusSchema,
  startedAt: z.number().nullable().optional(),
  finishedAt: z.number().nullable().optional(),
});

export const CloudStartupSchema = z.looseObject({
  steps: z.array(StartupStepSchema),
  current: StartupStepIdSchema.nullable().optional(),
  error: z.string().optional(),
});

/** `cloud` field of `conversation.read` and watch frames (sent on change only). */
export const CloudFieldSchema = z.looseObject({
  kind: TargetKindSchema,
  instance: z.string(),
  state: CloudStateSchema,
  startup: CloudStartupSchema.optional(),
  /** A failed start left a billable instance (Stop is allowed on it). */
  kept: z.literal(true).optional(),
  /** An auto-stop is announced: `at` is ms epoch. */
  autoStop: z.looseObject({ at: z.number(), reason: z.string() }).optional(),
  move: z.looseObject({ step: MoveStepIdSchema, status: StepStatusSchema }).optional(),
});
export type CloudField = z.infer<typeof CloudFieldSchema>;

// --- Approval risk (crates/monocode-core/src/approval_risk.rs) ---

export const RISK_LEVELS = ["low", "medium", "high", "payment"] as const;
export type RiskLevel = (typeof RISK_LEVELS)[number];
/** Information only: it never widens what a device may answer. Read it with {@link approvalRisk}. */
export const RiskSchema = z.enum(RISK_LEVELS).optional().catch("high");

/** A missing (an older desktop) or unknown level is `high`. */
export function approvalRisk(approval: { risk?: unknown }): RiskLevel {
  return RISK_LEVELS.find((level) => level === approval.risk) ?? "high";
}

/**
 * `approvals` field (sent on change only; an empty array clears). `label` is
 * `Approval.title`, `detail` is `Approval.detail`: provider text, untrusted. Only
 * present when the desktop advertises `approvals`.
 */
export const ApprovalSchema = z.looseObject({
  /** The desktop's own opaque id for this request (never the provider's), a string. */
  requestId: z.string().min(1).max(128),
  label: z.string(),
  detail: z.string(),
  /** The desktop cut the label or detail: the whole request cannot be shown, so allowing it is refused. */
  truncated: z.boolean().optional(),
  /** Describes the request; not a reason to approve it without asking. */
  risk: RiskSchema,
});
export type Approval = z.infer<typeof ApprovalSchema>;
export const ApprovalsFieldSchema = z.array(ApprovalSchema);

/**
 * `move` field (web devices only): how a move of the session to or from the cloud stands, also while the session is
 * local and has no `cloud`. `null`: none runs and none ended lately; a `conversation.read` always answers it, so its
 * absence there means a desktop that does not tell. `state` is one of `running`, `paused`, `cancelling`,
 * `awaitingConfirmation` (a person has to press Continue on the desktop), `done`, `cancelled` and `failed`; kept
 * open for newer desktops. `step` and `status` are those of `cloud.move`; `at` (ms epoch) is when it ended.
 */
export const MoveFieldSchema = z.looseObject({
  direction: z.enum(["toCloud", "toLocal"]),
  state: z.string(),
  step: z.string().optional(),
  status: z.string().optional(),
  /** Sanitized by the desktop. */
  error: z.string().optional(),
  at: z.number().optional(),
});
export type MoveField = z.infer<typeof MoveFieldSchema>;

/**
 * `unsent` field: a message of THIS device that was accepted to wake the instance (`queued: true`) and then dropped,
 * because the wake failed or its conversation did not load. `commandId` is the `id` of its `conversation.send`.
 */
export const UnsentFieldSchema = z.looseObject({
  commandId: z.string(),
  at: z.number(),
  /** `wake_failed`, `not_loaded` (the instance runs) or `wake_unfinished` (it may still start); more may come. */
  reason: z.string().optional(),
  error: z.string().optional(),
});
export type UnsentField = z.infer<typeof UnsentFieldSchema>;

/** Fields added to `conversation.read` results and watch frames for cloud sessions and approvals. */
export const CloudApprovalFields = {
  move: MoveFieldSchema.nullable().optional(),
  unsent: UnsentFieldSchema.nullable().optional(),
  /** `null`: the session is local again (it no longer runs on an instance); absent: unchanged in a frame. */
  cloud: CloudFieldSchema.nullable().optional(),
  approvals: ApprovalsFieldSchema.optional(),
};

// --- Queue (capability `messageQueue`) ---

/**
 * A message waiting in the conversation's queue (a session's follow-ups, or a Mono's outbox). `can*` say
 * what the desktop's own queue offers on it now. `version` changes with anything shown here and goes back
 * with a change, so a change never lands on words the device has not seen.
 */
export const QueuedMessageSchema = z.looseObject({
  id: z.string().min(1).max(256),
  version: z.string().min(1).max(64),
  text: z.string(),
  /** Names and kinds (`image` or `file`), never paths. */
  attachments: z.array(z.looseObject({ name: z.string(), kind: z.string() })).optional(),
  /** `plan`, `operator` or `orchestrator`: the message starts in that mode. */
  mode: z.string().optional(),
  /** The app's own message of a Mono chat; `text` only names what it is. */
  internal: z.boolean().optional(),
  /** The last try failed. */
  failed: z.boolean().optional(),
  /** The provider is taking it now. */
  sending: z.boolean().optional(),
  canEdit: z.boolean(),
  canRemove: z.boolean(),
  canSend: z.boolean(),
});
export type QueuedMessage = z.infer<typeof QueuedMessageSchema>;

/**
 * `queue` of `conversation.read` and watch frames: `null` when nothing waits. Absent means unchanged or
 * not known yet (a saved queue still loading), so keep what you have.
 */
export const MessageQueueSchema = z.looseObject({ paused: z.boolean(), items: z.array(QueuedMessageSchema) });
export type MessageQueue = z.infer<typeof MessageQueueSchema>;

// --- Watch frame (watch.rs `update`) ---

/**
 * One edit of a turn. `path` uses JSON array indexes and object keys; `from` and
 * `append` count UTF-16 code units; `remove` deletes the key or array item.
 */
export const WatchEditSchema = z.union([
  z.object({ path: z.array(z.union([z.string(), z.number()])), from: z.number().int().nonnegative(), append: z.string() }),
  z.object({ path: z.array(z.union([z.string(), z.number()])), remove: z.literal(true) }),
  z.object({ path: z.array(z.union([z.string(), z.number()])), value: z.unknown() }),
]);
export type WatchEdit = z.infer<typeof WatchEditSchema>;

export const WatchPatchSchema = z.object({ id: z.string(), edits: z.array(WatchEditSchema) });
export type WatchPatch = z.infer<typeof WatchPatchSchema>;

export const WatchFrameSchema = z.looseObject({
  usageLimit: UsageLimitSchema.nullable(),
  busy: z.boolean(),
  older: z.boolean(),
  /** Every turn id in order; `turns` carries only the changed ones. */
  order: z.array(z.string()),
  /** Present on the first frame and whenever it changes; `null` once answered. */
  question: QuestionPromptSchema.nullable().optional(),
  turns: z.array(TurnSchema),
  patches: z.array(WatchPatchSchema).optional(),
  ...CloudApprovalFields,
  /** Sent on change only, and in the first frame once known; `null` when nothing waits. */
  queue: MessageQueueSchema.nullable().optional(),
  /** The Chief conversation only: sent on the first frame and when it changes. */
  chief: ChiefExtraSchema.optional(),
});
export type WatchFrame = z.infer<typeof WatchFrameSchema>;
