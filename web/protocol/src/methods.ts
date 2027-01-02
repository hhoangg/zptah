// Every desktop method the web can call (architecture.md 7.1, 6.6, features.md 3):
// params and result schemas, permission class and transport. Derived from
//  - crates/monocode-core/src/mobile/host.rs (APP_METHODS, host-answered methods)
//  - crates/monocode-core/src/mobile/catalog.rs (workspace.list, sessions.list)
//  - crates/zptah-shell/src/shell/mobile_host.rs, crates/zptah-shell/src/mobile/project.rs, crates/zptah-monos/src/monos/mobile.rs
//  - mobile/src/features/** (read only, for the result shapes)
// Results type the fields the web needs and stay open (`z.looseObject`) so a newer
// desktop can add fields. `methods.json` is generated from METHODS (scripts/gen-vectors.ts).
import "./zod-config.ts";
import { z } from "zod";
import { MAX_MESSAGE_CHARS } from "./limits.ts";
import { MonoNeedsYouSchema } from "./needs-you.ts";
import { ChiefCatalogSchema, ChiefExtraSchema, ChiefMachinesResultSchema, ChiefProfileResultSchema, ChiefProposalResultSchema, ChiefProposalsResultSchema } from "./chief.ts";
import {
  AttachmentsSchema,
  HarnessSchema,
  ModelCatalogSchema,
  QuestionPromptSchema,
  QuestionReplySchema,
  SendableRuntimeModeSchema,
  TurnSchema,
  UsageLimitSchema,
} from "./wire.ts";
import {
  TerminalCloseParamsSchema,
  TerminalOpenParamsSchema,
  TerminalOpenResultSchema,
  TerminalReadParamsSchema,
  TerminalReadResultSchema,
  TerminalResizeParamsSchema,
  TerminalWriteParamsSchema,
} from "./terminal.ts";
import {
  CatalogStartupSchema,
  CloudApprovalFields,
  CloudStateSchema,
  SessionTargetSchema,
  MessageQueueSchema,
  WatchFrameSchema,
  RiskSchema,
} from "./watch.ts";

// Wire types are re-exported here so the WS-T stubs (question.ts, models.ts, session.ts)
// and consumers have one place for them.
export * from "./wire.ts";

// --- Classes and transports ---

/**
 * - `read` / `control`: fixed permission class (a read-only device may call `read`).
 * - `param`: depends on params; resolve with `classify()`.
 * - `denied`: never exposed, or denied for web in v1.
 * - `unsupportedWeb`: answered `code: unsupported` on the web transport.
 * - `terminal`: a real shell on the desktop. Not implied by `control`: it needs a Control device and the desktop's per-device
 *   "Allow web terminal" toggle (default off), and `terminal.open` re-authenticates with a one-time code on every open.
 */
export const METHOD_CLASSES = ["read", "control", "param", "denied", "unsupportedWeb", "terminal"] as const;
export type MethodClass = (typeof METHOD_CLASSES)[number];

/** `app`: forwarded to the app (APP_METHODS). `host`: answered in core (MobileHost::handle / watch). */
export const METHOD_TRANSPORTS = ["app", "host"] as const;
export type MethodTransport = (typeof METHOD_TRANSPORTS)[number];

export interface MethodDef<P extends z.ZodType = z.ZodType, R extends z.ZodType = z.ZodType> {
  class: MethodClass;
  transport: MethodTransport;
  /** Only the QUIC transport can call it (`device.enroll`); the Noise link never does. */
  quicOnly?: boolean;
  params: P;
  result: R;
}

function method<P extends z.ZodType, R extends z.ZodType>(def: MethodDef<P, R>): MethodDef<P, R> {
  return def;
}

// --- Shared schemas ---

const ConversationId = z.string().min(1).max(256);
/** One queued message, as `queue` of the conversation names it. */
const QueuedMessageRef = { conversationId: ConversationId, messageId: z.string().min(1).max(256), version: z.string().min(1).max(64) };
/** Only `done` changed anything. `alreadySent`: the provider has it; `changed`: not the version the device saw. */
export const QUEUE_OUTCOMES = ["done", "changed", "alreadySent", "gone", "unavailable"] as const;
export type QueueOutcome = (typeof QUEUE_OUTCOMES)[number];
const QueueOutcomeResult = z.looseObject({ sessionId: z.string(), outcome: z.enum(QUEUE_OUTCOMES) });
const ProjectId = z.string().min(1);
const Empty = z.object({});
const Open = z.looseObject({});
const Json = z.unknown();
/** `{sessionId}` as most session commands answer (`json!({"sessionId": ...})`). */
const SessionAck = z.looseObject({ sessionId: z.string().optional() });
const ModelSettings = z.record(z.string().max(64), z.string().max(64));
const WorktreePath = z.string().optional();

// --- Host health (host.health, capability `hostHealth`) ---

/** A heavy process a session of this desktop started. Only the executable name: arguments can hold secrets. */
export const HostProcessSchema = z.looseObject({
  pid: z.number().int().nonnegative(),
  name: z.string().max(64),
  /** The session that owns it, as the catalog names it. */
  sessionId: z.string().min(1).max(256),
  cpuPercent: z.number().nonnegative(),
  memoryBytes: z.number().nonnegative(),
  /** The provider process itself rather than a tool it started. */
  agent: z.boolean(),
});

export const HostHealthResultSchema = z.looseObject({
  /** `null` while the desktop has no reading (its first one) or its system gives none. */
  cpuPercent: z.number().min(0).nullable(),
  memory: z.looseObject({ usedBytes: z.number().nonnegative(), totalBytes: z.number().positive() }).nullable(),
  /** The 1, 5 and 15 minute load averages (not on Windows). */
  load: z.tuple([z.number(), z.number(), z.number()]).nullable(),
  /** CPU or memory has stayed high for a while, by the thresholds of the desktop's own warning. */
  highUsage: z.looseObject({ active: z.boolean(), reasons: z.array(z.string()) }),
  processes: z.array(HostProcessSchema).max(32),
  /** How often the desktop takes a new reading; asking more often only repeats the last one. */
  intervalMs: z.number().int().positive(),
});
export type HostHealth = z.infer<typeof HostHealthResultSchema>;
export type HostProcess = z.infer<typeof HostProcessSchema>;

// --- Catalog (workspace.list, sessions.list) ---

/**
 * Where Claude Code compacts a conversation: `standard` near 400K tokens (its own default on 1M models), `full` only near the
 * model's whole window. Other harnesses compact at their own window and take no choice.
 */
export const COMPACT_WINDOWS = ["standard", "full"] as const;
export const CompactWindowSchema = z.enum(COMPACT_WINDOWS);
export type CompactWindow = z.infer<typeof CompactWindowSchema>;

export const SessionCardSchema = z.looseObject({
  id: z.string(),
  projectId: z.string(),
  monoId: z.string().optional(),
  title: z.string(),
  harness: z.string(),
  model: z.string(),
  modelName: z.string().optional(),
  branch: z.string(),
  worktreePath: z.string().optional(),
  /** What the desktop reports: may be `full-access`. */
  runtimeMode: z.string().optional(),
  updatedAt: z.number(),
  busy: z.boolean().optional(),
  waiting: z.enum(["approval", "question"]).optional(),
  // The context meter of an open conversation (absent while the desktop has not opened it or the harness has not reported its
  // window). `contextThreshold` is where the harness compacts: the window itself unless it compacts earlier.
  contextUsed: z.number().nonnegative().optional(),
  contextWindow: z.number().positive().optional(),
  contextThreshold: z.number().positive().optional(),
  /** The compact window that applies (Claude Code only), and the conversation's own pick of it, `null` when it made none. */
  compactWindow: CompactWindowSchema.optional(),
  compactWindowOverride: CompactWindowSchema.nullable().optional(),
  // Web transport only (architecture.md 6.6)
  target: SessionTargetSchema.optional(),
  cloudState: CloudStateSchema.optional(),
  startup: CatalogStartupSchema.optional(),
});
export type SessionCard = z.infer<typeof SessionCardSchema>;

export const ProjectCardSchema = z.looseObject({
  id: z.string(),
  name: z.string(),
  path: z.string(),
  machine: z.string().optional(),
  branch: z.string().optional(),
  color: z.string().optional(),
  mascot: z.string().optional(),
  additions: z.number().optional(),
  deletions: z.number().optional(),
  busy: z.boolean().optional(),
  defaultHarness: z.string().optional(),
  defaultModel: z.string().optional(),
  defaultModelName: z.string().optional(),
  defaultRuntimeMode: z.string().optional(),
});

export const MonoCardSchema = z.looseObject({
  id: z.string(),
  name: z.string(),
  mascot: z.string().optional(),
  color: z.string().optional(),
  projectIds: z.array(z.string()).optional(),
  unread: z.number().optional(),
  status: z.string().optional(),
  needsYou: MonoNeedsYouSchema.optional().catch(undefined),
  /** While Compact now runs on this Mono: `checkpoint` (it saves CHECKPOINT.md first) or `compacting`. */
  compactPhase: z.string().optional(),
  lastMessage: z.string().optional(),
  lastActiveAt: z.number().optional(),
  harness: z.string().optional(),
  model: z.string().optional(),
  subsessions: z.looseObject({ harness: z.string().optional(), model: z.string().optional(), effort: z.string().optional(), account: z.string().optional() }).nullable().optional(),
});

/** The most characters of a folder name (`folder.create`, `folder.rename`). */
export const FOLDER_NAME_MAX = 100;
/** The most sessions one `folder.create` takes. */
export const FOLDER_CREATE_MAX = 50;

/**
 * A session folder of one project, as the desktop's sidebar keeps it (web devices only; a phone's catalog has
 * none). `sessionIds` are the sessions this device sees, in the desktop's order; a folder with none is not sent.
 * `collapsed` is the desktop's own state: the web starts from it and keeps its own toggle.
 */
export const FolderCardSchema = z.looseObject({
  id: z.string(),
  projectId: z.string(),
  name: z.string(),
  sessionIds: z.array(z.string()),
  collapsed: z.boolean().optional(),
  /** Index into the desktop's folder palette (1 to 8); absent for the default wash. */
  colorIndex: z.number().int().positive().optional(),
  /** A custom `#rrggbb` color. */
  customColor: z.string().regex(/^#[0-9a-fA-F]{6}$/).optional(),
});
export type FolderCard = z.infer<typeof FolderCardSchema>;

export const WorkspaceListResultSchema = z.looseObject({
  projects: z.array(ProjectCardSchema),
  monos: z.array(MonoCardSchema),
  sessions: z.array(SessionCardSchema),
  /**
   * Sessions a Mono started that the desktop's sidebar hides, so `sessions` leaves them out; each has its `monoId`. Every one that
   * runs or waits for the user, and the 20 most recent others, newest first (`sessions.list` with `includeMonoSessions` has them
   * all). Absent on older desktops (capability `monoSessions`).
   */
  monoSessions: z.array(SessionCardSchema).optional(),
  /** Session folders, in the desktop's order, per project (absent on older desktops). */
  folders: z.array(FolderCardSchema).optional(),
  /** Capability flags the catalog has always carried (absent on older desktops). */
  monoTools: z.boolean().optional(),
  monoFiles: z.boolean().optional(),
  push: z.boolean().optional(),
  /** The Chief (absent on an older desktop and on a device narrowed to some projects or Monos). */
  chief: ChiefCatalogSchema.optional(),
});

export const SessionsListParamsSchema = z.object({
  projectId: ProjectId,
  query: z.string().optional(),
  offset: z.number().int().min(0).optional(),
  /** The desktop clamps to 1..100, default 30. */
  limit: z.number().int().min(1).max(100).optional(),
  since: z.number().optional(),
  hiddenHarnesses: z.array(z.string()).optional(),
  /** Also list the project's sessions a Mono started that the sidebar hides, each with its `monoId` (capability `monoSessions`). */
  includeMonoSessions: z.boolean().optional(),
});

// --- Session start / configure params ---

/**
 * `target` of `session.start` (architecture.md 6.6): only these keys. `kit`, `template`,
 * `image`, `cpus`, `memory`, `ttl` are rejected here (the desktop answers `forbidden`).
 */
export const SessionStartTargetSchema = z.strictObject({
  kind: z.enum(["codespace", "sandbox"]),
  /** `"new"` or a name from `cloud.instances`. */
  instance: z.string().min(1).optional(),
  branch: z.string().optional(),
  /** Codespace machine, from `cloud.startOptions`. */
  machine: z.string().optional(),
  /** Sandbox preset, from `cloud.startOptions`. */
  size: z.string().optional(),
});
export type SessionStartTarget = z.infer<typeof SessionStartTargetSchema>;

/**
 * `runtimeMode` is `SendableRuntimeModeSchema`, plus `full-access` on a Mono's own chat only (`conversationId:
 * mono:<id>`, capability `monoFullAccess`): that call also carries `confirmFullAccess` and a single-use passkey
 * `ticket`. The desktop refuses `full-access` on any other conversation and from any phone.
 */
/** A `session.configure` that sets a Mono's own chat to Full access: confirmed, with a passkey ticket. */
function isMonoFullAccess(p: { conversationId?: unknown; confirmFullAccess?: unknown; ticket?: unknown }): boolean {
  return typeof p.conversationId === "string" && /^mono:./.test(p.conversationId) && p.confirmFullAccess === true && typeof p.ticket === "string" && p.ticket !== "";
}

export const SessionConfigureParamsSchema = z.object({
  conversationId: ConversationId,
  harness: HarnessSchema.optional(),
  model: z.string().max(256).optional(),
  modelSettings: ModelSettings.optional(),
  runtimeMode: z.union([SendableRuntimeModeSchema, z.literal("full-access")]).optional(),
  /** The user confirmed the Full access warning (only with `runtimeMode: full-access`). */
  confirmFullAccess: z.literal(true).optional(),
  /** A passkey ticket for the Mono (only with `runtimeMode: full-access`). */
  ticket: z.string().min(1).max(4096).optional(),
  providerAccountId: z.string().optional(),
  /**
   * The user picked `providerAccountId` for this request. Without it the desktop ignores the account:
   * older clients resend the account they last saw with every change, and a stale one must not switch.
   */
  switchAccount: z.literal(true).optional(),
  /** This conversation's own compact window (Claude Code only; another harness ignores it). Applies on the next turn. */
  compactWindow: CompactWindowSchema.optional(),
}).refine((p) => p.runtimeMode !== "full-access" || isMonoFullAccess(p), {
  message: "Full access is set only on a Mono's chat, with the warning confirmed and a passkey ticket",
  path: ["runtimeMode"],
});

export const SessionStartParamsSchema = z.object({
  projectId: ProjectId,
  text: z.string().max(MAX_MESSAGE_CHARS),
  attachments: AttachmentsSchema.optional(),
  harness: HarnessSchema.optional(),
  model: z.string().max(256).optional(),
  modelSettings: ModelSettings.optional(),
  runtimeMode: SendableRuntimeModeSchema.optional(),
  providerAccountId: z.string().optional(),
  worktreePath: WorktreePath,
  workspaceMode: z.literal("worktree").optional(),
  monoId: z.string().optional(),
  /** Cloud start; allowed only while the desktop toggle "Remote cloud start" is on. */
  target: SessionStartTargetSchema.optional(),
});

// --- Slash commands (the `/` menu of a session composer) ---

/** The commands `commands.run` executes on an existing session. Skills and Add to folder need no such call. */
export const SLASH_RUN_COMMANDS = ["plan", "operator", "orchestrator", "draft", "btw", "compact"] as const;
export type SlashRunCommand = (typeof SLASH_RUN_COMMANDS)[number];

/** One row of the menu. `id` of a skill is its name: the web inserts `/<id> ` into the message. */
export const SlashCommandSchema = z.looseObject({
  id: z.string(),
  kind: z.enum(["builtin", "skill"]),
  label: z.string(),
  detail: z.string(),
  /** A name for the web's own icon set: the command id, or `skill`. */
  icon: z.string(),
  available: z.boolean(),
  /** Why it is not available, in a plain sentence. */
  reason: z.string().optional(),
  /** Draft, Plan, Operator and Orchestrator change how the next message is sent. */
  mode: z.boolean(),
  /** The mode is on for this session on the desktop. */
  active: z.boolean(),
});
export type SlashCommand = z.infer<typeof SlashCommandSchema>;

export const CommandsListParamsSchema = z.object({
  /** The session whose menu this is. Without it, `projectId` asks for the menu of a new session. */
  conversationId: ConversationId.optional(),
  projectId: ProjectId.optional(),
  harness: HarnessSchema.optional(),
});

export const CommandsRunParamsSchema = z.object({
  conversationId: ConversationId,
  command: z.enum(SLASH_RUN_COMMANDS),
  /** Plan, Operator, Orchestrator: set the mode on or off. Without it the desktop flips it. */
  enabled: z.boolean().optional(),
  /** Draft and Side question: the message. */
  text: z.string().max(MAX_MESSAGE_CHARS).optional(),
});

// --- Git ---

export const GIT_ACTIONS = ["stage", "unstage", "stageAll", "unstageAll", "generate", "commit", "sync", "pr"] as const;
export const GitActionParamsSchema = z.object({
  projectId: ProjectId,
  worktreePath: WorktreePath,
  action: z.enum(GIT_ACTIONS),
  paths: z.array(z.string()).optional(),
  message: z.string().optional(),
  /** `commit` with `push: true` or `createPr: true` pushes: denied unless "Remote push in Git" is on. */
  push: z.boolean().optional(),
  createPr: z.boolean().optional(),
  harness: HarnessSchema.optional(),
  /** `branch` and `head` of `project.git` as the user confirmed them: the desktop refuses when either differs now. */
  expectedBranch: z.string().optional(),
  expectedHead: z.string().optional(),
});

const ProjectScope = { projectId: ProjectId, worktreePath: WorktreePath };

// --- Cloud (architecture.md 6.6) ---

export const STOP_REPORTS = ["stopping", "takingLong", "stillRunning"] as const;

export const CloudInstanceSchema = z.looseObject({
  kind: z.enum(["codespace", "sandbox"]),
  instance: z.string(),
  displayName: z.string(),
  state: CloudStateSchema,
  rawState: z.string().optional(),
  lastUsedAt: z.number().nullable().optional(),
  sessions: z.array(z.looseObject({ sessionId: z.string(), title: z.string(), busy: z.boolean() })),
  costEstimatePerHour: z.number().optional(),
  stopReport: z.enum(STOP_REPORTS).optional(),
  /** The last stop failed after it was answered: why, sanitized. */
  stopError: z.string().optional(),
  /** The last stop was accepted, but something may start the instance again (it came after the answer), sanitized. */
  stopWarning: z.string().optional(),
});

export const CloudInstancesResultSchema = z.looseObject({
  instances: z.array(CloudInstanceSchema),
  backends: z.array(z.looseObject({ kind: z.string(), ready: z.boolean().optional() })).optional(),
  /** Billing instances the device's selection hides: shown as "N other instances". */
  otherCount: z.number().int().nonnegative().optional(),
  /** True while the desktop is still reading some instances: the list is partial, ask again shortly. */
  loading: z.boolean().optional(),
});

export const CloudStopParamsSchema = z.union([
  z.object({ sessionId: z.string().min(1) }),
  z.object({ kind: z.enum(["codespace", "sandbox"]), instance: z.string().min(1) }),
]);

const SessionIdParams = z.object({ sessionId: z.string().min(1) });

export const CloudStartOptionsResultSchema = z.looseObject({
  backends: z.array(z.looseObject({ kind: z.string(), ready: z.boolean() })),
  branches: z.array(z.string()).optional(),
  machines: z.array(z.looseObject({ id: z.string().optional(), name: z.string().optional() })).optional(),
  sizes: z.array(z.looseObject({ id: z.string().optional(), name: z.string().optional() })).optional(),
});

// --- Workflows (read-only) ---

/**
 * Loose on purpose: the desktop passes run and node records through as they are stored, so a status or a
 * field a later desktop adds (a node waiting for the user, a queued run, a skipped node) needs no protocol
 * change. The screen shows what it knows and tolerates the rest.
 */
export const WorkflowSummarySchema = z.looseObject({
  id: z.string(),
  name: z.string(),
  description: z.string().nullish(),
  enabled: z.boolean(),
  needsReview: z.boolean().optional(),
  triggers: z.array(z.looseObject({ id: z.string(), type: z.string(), label: z.string() })),
  /** Milliseconds since the epoch; null when nothing is scheduled. */
  nextRunAt: z.number().nullish(),
  lastRun: z.looseObject({ status: z.string(), startedAt: z.number() }).nullish(),
  /** True when the desktop could not read the run history: that is not the same as "never run". */
  lastRunUnreadable: z.boolean().optional(),
});

export const WorkflowsListResultSchema = z.looseObject({ workflows: z.array(WorkflowSummarySchema) });

export const WorkflowNodeRunSchema = z.looseObject({
  nodeId: z.string(),
  branch: z.string().optional(),
  status: z.string(),
  title: z.string().nullish(),
  type: z.string().nullish(),
  output: z.unknown().optional(),
  error: z.string().nullish(),
  startedAt: z.number().nullish(),
  endedAt: z.number().nullish(),
  /** Session ids (as `sessions.list` shows them) of the sessions this device may open. */
  sessions: z.array(z.string()).optional(),
});

export const WorkflowRunSchema = z.looseObject({
  id: z.string(),
  status: z.string(),
  caller: z.looseObject({ kind: z.string(), monoId: z.string().optional() }),
  startedAt: z.number(),
  endedAt: z.number().nullish(),
  durationMs: z.number().nullish(),
  summary: z.looseObject({ title: z.string(), text: z.string() }).nullish(),
  error: z.string().nullish(),
  nodes: z.array(WorkflowNodeRunSchema),
  sessions: z.array(z.string()).optional(),
  /** The desktop left the step outputs of this run out to keep the reply small. */
  outputsDropped: z.boolean().optional(),
  /** The desktop left the last steps of this run out to keep the reply small. */
  nodesTruncated: z.boolean().optional(),
});

export const WorkflowsRunsResultSchema = z.looseObject({
  /** Null when the workflow does not exist or this device may not see it. */
  workflow: z.looseObject({ id: z.string(), name: z.string() }).nullable(),
  runs: z.array(WorkflowRunSchema),
  /** How many of the oldest runs the desktop left out to keep the reply small. */
  runsDropped: z.number().optional(),
});

// --- Mono ---

const MonoFile = z.enum(["soul", "memory", "playbook"]);
/** What a visual control sends: null (button), a boolean (toggle), text of at most 4096 bytes (input), an index (select, tabs) or a number (slider). */
const VisualEventValue = z.union([z.null(), z.boolean(), z.string().max(4096), z.number()]);
const MonoEmojiHash = z.string().regex(/^[0-9a-f]{64}$/);
const MonoEmojiMime = z.enum(["image/png", "image/jpeg", "image/gif", "image/webp"]);
/** `mono.profile` stays open; `resetFiles` is what the desktop's reset dialog offers (absent without a saved conversation or on an old desktop; a malformed one reads as absent). */
// A Mono's open browser approval card (crates/monocode-core/src/mono/browser/trust/remote.rs). The text is the
// desktop's, built from what the page said: untrusted, shown as plain text only. `answerable` is false for a card
// about money, which is answered only on the computer (`readOnlyReason` says so); Deny is still accepted.
export const BrowserApprovalSchema = z.looseObject({
  id: z.string().min(1).max(128),
  monoId: z.string(),
  tool: z.string(),
  site: z.string(),
  createdMs: z.number(),
  expiresMs: z.number(),
  headline: z.string(),
  lines: z.array(z.string()),
  purpose: z.string().nullable(),
  categories: z.array(z.string()),
  allowOnce: z.string(),
  allowConversation: z.string().nullable(),
  deny: z.string(),
  answerable: z.boolean(),
  readOnlyReason: z.string().nullable(),
  risk: RiskSchema,
});
export type BrowserApproval = z.infer<typeof BrowserApprovalSchema>;
export const BrowserApprovalsResultSchema = z.looseObject({
  cards: z.array(BrowserApprovalSchema),
  // The desktop's "remote approvals" toggle: off means the cards are shown but cannot be answered here.
  remoteApprovals: z.boolean(),
});

/** A trust level of a Mono's browser. */
export const BrowserTrustSchema = z.enum(["read-only", "act", "full-auto"]);
export type BrowserTrust = z.infer<typeof BrowserTrustSchema>;
/** `mono.browserSettings` and the answer of `mono.browserUpdate`. No path and no secret. */
export const MonoBrowserSettingsResultSchema = z.looseObject({
  monoId: z.string(),
  setting: z.looseObject({
    enabled: z.boolean(),
    profileId: z.string(),
    profileName: z.string(),
    /** Every profile the Mono may use; `profileId` (the default) is one of them. Absent on a desktop that knows only one. */
    allowedProfileIds: z.array(z.string()).optional(),
    trust: BrowserTrustSchema.catch("read-only"),
    blockedOrigins: z.array(z.string()),
    allowedOrigins: z.array(z.string()),
  }),
  profiles: z.array(z.object({ id: z.string(), name: z.string() })),
  /** Always true on current desktops (raising needs only a passkey ticket); false on older ones, which need their opt-in. */
  setupAllowed: z.boolean(),
  levels: z.array(z.looseObject({ id: z.string(), label: z.string(), explanation: z.string() })).catch([]),
  /** The exact warning the desktop shows before Full auto; the web shows it before asking for a ticket. */
  fullAutoWarning: z.string(),
});
export type MonoBrowserSettingsResult = z.infer<typeof MonoBrowserSettingsResultSchema>;
/** The heartbeat intervals of the desktop's own Mono settings, in minutes; 0 is off (`heartbeatMinutes` of `mono.update`). */
export const MONO_HEARTBEAT_MINUTES = [0, 15, 30, 60, 120] as const;

/**
 * A Mono's browser as `mono.profile` reports it: read only, there is no write path (it is changed on the computer).
 * The profile is the Ardia profile's name, never its id or path. Activity rows carry the site (origin) only, never a
 * path, query or typed value. A malformed block reads as absent (an older desktop sends none).
 */
export const MonoBrowserStatusSchema = z.looseObject({
  enabled: z.boolean(),
  profile: z.string().nullable(),
  trust: z.enum(["read-only", "act", "full-auto"]).catch("read-only"),
  trustLabel: z.string(),
  blockedOrigins: z.array(z.string()),
  allowedOrigins: z.array(z.string()),
  blockedCount: z.number().int().nonnegative(),
  allowedCount: z.number().int().nonnegative(),
  activity: z.array(z.looseObject({ at: z.number(), tool: z.string(), summary: z.string(), site: z.string() })),
});
export type MonoBrowserStatus = z.infer<typeof MonoBrowserStatusSchema>;

/** A Mono action (`mono::quick_actions`): a one-click button the user defined on the desktop. Run it with `mono.runAction`. */
export const MonoQuickActionSchema = z.looseObject({
  id: z.string(),
  name: z.string(),
  prompt: z.string(),
});
export type MonoQuickAction = z.infer<typeof MonoQuickActionSchema>;

/** A rule the browser always enforces for every Mono (today only `payments-ask`). Read only. */
export const MonoHardRuleSchema = z.looseObject({ id: z.string(), title: z.string(), enforced: z.string() });
export type MonoHardRule = z.infer<typeof MonoHardRuleSchema>;

export const MonoProfileResultSchema = z.looseObject({
  resetFiles: z.object({ label: z.string(), supported: z.boolean(), note: z.string().optional() }).optional().catch(undefined),
  // The heartbeat (0 = off) and the intervals the desktop offers, and whether other Monos may message this one.
  heartbeatMinutes: z.number().int().nonnegative().optional().catch(undefined),
  heartbeatIntervals: z.array(z.number().int().positive()).optional().catch(undefined),
  acceptPeerMessages: z.boolean().optional().catch(undefined),
  // Whether the opt-in nightly check (a habit with id `nightly-check`) is on. Set on the desktop only.
  nightlyCheck: z.boolean().optional().catch(undefined),
  // The Mono's actions, defined on the desktop. Absent on an older desktop.
  quickActions: z.array(MonoQuickActionSchema).optional().catch(undefined),
  browser: MonoBrowserStatusSchema.optional().catch(undefined),
  // The hard rules the browser enforces. Absent on an older desktop.
  hardRules: z.array(MonoHardRuleSchema).optional().catch(undefined),
  needsYou: MonoNeedsYouSchema.optional().catch(undefined),
});
export type MonoProfileResult = z.infer<typeof MonoProfileResultSchema>;
const MonoSubsessions = z.object({
  harness: HarnessSchema.optional(),
  model: z.string().max(256).optional(),
  effort: z.string().max(256).optional(),
  // An account id of the desktop's list (`models.list` `accounts`): never a label, token or email.
  account: z.string().min(1).max(128).optional(),
});

// --- Device selection (architecture.md 7.1, features.md 3.3) ---

export const SelectionItemSchema = z.object({ ref: z.string(), name: z.string(), shared: z.boolean(), id: z.string().optional() });
export type SelectionItem = z.infer<typeof SelectionItemSchema>;

/** `null` means all. */
export const DeviceSelectionSchema = z.object({
  projects: z.array(z.string()).nullable(),
  monos: z.array(z.string()).nullable(),
  /**
   * Every project and Mono of the host's catalog, shared or not (web devices of a desktop that knows how to widen;
   * absent on older desktops). `ref` is an opaque handle valid until the desktop restarts; `id` is present only
   * when `shared` is true. An unshared item exposes its name only: never an id, a path or any content (security.md G13).
   */
  available: z.object({ projects: z.array(SelectionItemSchema), monos: z.array(SelectionItemSchema) }).optional(),
  /** True when this device may add to its selection (a web device with Control access). */
  canWiden: z.boolean().optional(),
});
export type DeviceSelection = z.infer<typeof DeviceSelectionSchema>;

// --- The table ---

/** Cloud settings read model: no token, PAT, password or address ever appears in it. */
export const CloudSettingsStateSchema = z.looseObject({
  copyClaudeSetup: z.looseObject({ enabled: z.boolean(), instructions: z.boolean(), noticeAccepted: z.boolean(), notice: z.string() }),
  github: z.looseObject({ signedIn: z.boolean(), user: z.string().nullable(), codespaceScope: z.boolean() }),
  dockerAccounts: z.array(
    z.looseObject({
      id: z.string(),
      dockerId: z.string(),
      status: z.enum(["valid", "revoked", "missing_scope", "unchecked"]),
      statusLabel: z.string(),
      expiresAt: z.number().nullable(),
      usedBy: z.array(z.string()),
    }),
  ),
  projects: z.array(
    z.looseObject({
      projectId: z.string(),
      name: z.string(),
      defaultBackend: z.enum(["codespace", "sandbox"]),
      sandboxConfigured: z.boolean(),
      dockerAccount: z.string().nullable(),
      codespace: z.looseObject({
        baseRef: z.string(),
        devcontainerPath: z.string(),
        machine: z.string().nullable(),
        idleTimeoutMinutes: z.number(),
      }),
    }),
  ),
  codespaceIdleMinutes: z.looseObject({ min: z.number(), max: z.number() }),
  /** True for a device limited to some projects: the kit and the Docker accounts are the desktop's, refused with `not_selected`. */
  scoped: z.boolean().default(false),
});

/** What removing a Docker account touches; `lines` is the desktop's own confirmation text. */
export const CloudRemovalPlanSchema = z.looseObject({
  planId: z.string(),
  accountId: z.string(),
  dockerId: z.string(),
  lines: z.array(z.string()),
  projects: z.array(z.string()),
  live: z.array(z.looseObject({ name: z.string(), state: z.string() })),
  unchecked: z.array(z.string()),
  stale: z.array(z.string()),
  checkError: z.string().nullable(),
});

export type CloudSettingsState = z.infer<typeof CloudSettingsStateSchema>;
export type CloudRemovalPlan = z.infer<typeof CloudRemovalPlanSchema>;

export const MonoBoardState = z.enum(["todo", "doing", "waiting", "done", "dropped"]);
export const MonoBoardPriority = z.enum(["high", "normal", "low"]);
export const MonoBoardItemSchema = z.looseObject({
  id: z.string(),
  title: z.string(),
  state: MonoBoardState,
  priority: MonoBoardPriority,
  waitingOn: z.string().nullable().optional(),
  checkAt: z.string().nullable().optional(),
  checkDue: z.boolean().optional(),
  needsUser: z.boolean().optional(),
  links: z.array(z.string()).optional(),
  notes: z
    .array(z.looseObject({ at: z.number(), by: z.enum(["mono", "habit", "user"]), body: z.string() }))
    .optional(),
  createdAt: z.number().optional(),
  updatedAt: z.number().optional(),
  closedAt: z.number().nullable().optional(),
});
export const MonoBoardSchema = z.looseObject({
  items: z.array(MonoBoardItemSchema),
  open: z.number().int().nonnegative(),
  closed: z.number().int().nonnegative(),
});
export type MonoBoardItem = z.infer<typeof MonoBoardItemSchema>;

// A Mono's audit trail (`mono.actionLog`): every action of the Mono that changed something, newest first, with what,
// why, based on what, the level it ran at (rows written before levels were removed carry Observe or Propose; new rows
// are always Act) and who approved it and when. Rows are append-only on the desktop and masked
// there (no secrets); the device only reads them.
export const MONO_ACTION_OUTCOMES = ["done", "failed", "refused", "waiting", "declined", "expired"] as const;
export const MonoActionOutcomeSchema = z.enum(MONO_ACTION_OUTCOMES);
/** The level a logged action ran at. */
export const MonoActionLevelSchema = z.enum(["observe", "propose", "act"]);
export const MonoActionEntrySchema = z.looseObject({
  seq: z.number().int(),
  at: z.number(),
  action: z.string(),
  class: z.string(),
  classLabel: z.string(),
  level: MonoActionLevelSchema,
  levelLabel: z.string(),
  outcome: MonoActionOutcomeSchema,
  outcomeLabel: z.string(),
  approver: z.enum(["autonomy", "computer", "device", "chief"]).optional(),
  approverLabel: z.string().optional(),
  approvedAt: z.number().optional(),
  what: z.string(),
  why: z.string().optional(),
  basedOn: z.string().optional(),
  task: z.string().optional(),
  rule: z.string().optional(),
  ruleTitle: z.string().optional(),
  result: z.string().optional(),
});
const MonoActionChoiceSchema = z.looseObject({ id: z.string(), label: z.string() });
export const MonoActionLogSchema = z.looseObject({
  entries: z.array(MonoActionEntrySchema),
  more: z.boolean(),
  classes: z.array(MonoActionChoiceSchema),
  outcomes: z.array(MonoActionChoiceSchema),
});
export type MonoActionEntry = z.infer<typeof MonoActionEntrySchema>;

/**
 * One entry of the desktop's shared vault (`vault.*`), for every Mono. Never carries the value: only `vault.reveal`
 * returns one, behind a passkey ticket. The desktop keeps the values encrypted.
 */
export const VAULT_MAX_ENTRIES = 500;
export const VAULT_MAX_VALUE_BYTES = 8192;
export const VaultEntrySchema = z.looseObject({
  id: z.string(),
  name: z.string(),
  origin: z.string().optional(),
  username: z.string().optional(),
  note: z.string().optional(),
  updatedAt: z.number(),
});
export type VaultEntry = z.infer<typeof VaultEntrySchema>;
const VaultName = z.string().min(1).max(120);
const VaultValue = z
  .string()
  .min(1)
  .refine((value) => new TextEncoder().encode(value).length <= VAULT_MAX_VALUE_BYTES, { message: `At most ${VAULT_MAX_VALUE_BYTES} bytes` });
const VaultOrigin = z.string().max(512);
const VaultUsername = z.string().max(512);
const VaultNote = z.string().max(2000);

export const METHODS = {
  // The `/` menu (capability `slashCommands`)
  "commands.list": method({
    class: "read",
    transport: "app",
    params: CommandsListParamsSchema,
    result: z.looseObject({ commands: z.array(SlashCommandSchema) }),
  }),
  "commands.run": method({
    class: "control",
    transport: "app",
    params: CommandsRunParamsSchema,
    result: z.looseObject({ command: z.string(), active: z.boolean().optional(), message: z.string().optional() }),
  }),

  // Conversations
  "conversation.read": method({
    class: "read",
    transport: "app",
    params: z.object({ conversationId: ConversationId }),
    result: z.looseObject({
      id: z.string().optional(),
      messages: z.array(z.unknown()).optional(),
      turns: z.array(TurnSchema),
      busy: z.boolean().optional(),
      usageLimit: UsageLimitSchema.nullable().optional(),
      older: z.boolean(),
      question: QuestionPromptSchema.nullable().optional(),
      ...CloudApprovalFields,
      /** Only on the `chief` conversation. */
      chief: ChiefExtraSchema.optional(),
      queue: MessageQueueSchema.nullable().optional(),
    }),
  }),
  "conversation.older": method({
    class: "read",
    transport: "app",
    params: z.object({ conversationId: ConversationId, before: z.string(), limit: z.number().int().min(1).max(100).optional() }),
    result: z.looseObject({ turns: z.array(TurnSchema), older: z.boolean() }),
  }),
  /**
   * A scaled-down JPEG of a picture attached to a user message (capability `messageAttachments`). The message is named by the
   * ids of `conversation.read` or `conversation.older` and the file by its place in the item's `files`; the desktop takes
   * the path from the message's own stored list, never from the call. Refusals: `not_found` (no such attachment, or the
   * file is gone or changed), `unsupported_target` (not a picture, or a broken one), `too_large`, `not_selected`, `busy`.
   */
  "conversation.attachment": method({
    class: "read",
    transport: "app",
    params: z.object({
      conversationId: ConversationId,
      turnId: z.string().min(1).max(256),
      itemId: z.string().min(1).max(256),
      index: z.number().int().min(0),
      /** Longest side in pixels, for a thumbnail. Default and most: 1600. The desktop clamps it to 64 at least. */
      maxSide: z.number().int().min(1).optional(),
    }),
    result: z.looseObject({
      name: z.string(),
      mime: z.literal("image/jpeg"),
      encoding: z.literal("base64"),
      width: z.number().int().positive(),
      height: z.number().int().positive(),
      /** At most 1 MiB before base64. */
      data: z.string(),
    }),
  }),
  "conversation.watch": method({
    class: "read",
    transport: "host",
    params: z.object({
      conversationId: ConversationId,
      /** How many of the latest turns to open on. */
      tail: z.number().int().min(0).optional(),
      /** First turn id the client already has. */
      from: z.string().max(256).optional(),
      incremental: z.boolean().optional(),
    }),
    /** Each frame of the stream (the `watching` ack carries no result). */
    result: WatchFrameSchema,
  }),
  "conversation.send": method({
    class: "control",
    transport: "app",
    params: z.object({
      conversationId: ConversationId,
      text: z.string().max(MAX_MESSAGE_CHARS),
      attachments: AttachmentsSchema.optional(),
      /**
       * Consent to wake a stopped cloud instance (billable). Without it a send to a session whose
       * instance would be woken is refused with `wake_required` (architecture.md 6.6).
       */
      wake: z.literal(true).optional(),
    }),
    /** `wake` and `queued`: the send woke a stopped cloud instance (web transport, architecture.md 6.6). */
    result: z.looseObject({ sessionId: z.string().optional(), wake: z.boolean().optional(), queued: z.boolean().optional() }),
  }),

  // Changes to a queued message (capability `messageQueue`). `messageId` and `version` are those of `queue`.
  "conversation.waitingEdit": method({
    class: "control",
    transport: "app",
    params: z.object({ ...QueuedMessageRef, text: z.string().max(MAX_MESSAGE_CHARS) }),
    result: QueueOutcomeResult,
  }),
  "conversation.waitingRemove": method({
    class: "control",
    transport: "app",
    params: z.object(QueuedMessageRef),
    result: QueueOutcomeResult,
  }),
  "conversation.waitingSend": method({
    class: "control",
    transport: "app",
    params: z.object(QueuedMessageRef),
    result: QueueOutcomeResult,
  }),

  // Models and accounts
  "models.list": method({
    class: "read",
    transport: "app",
    params: z.object({ conversationId: ConversationId.optional(), projectId: ProjectId.optional() }),
    result: ModelCatalogSchema,
  }),
  "accounts.usage": method({
    class: "param", // read, or control with refresh: true
    transport: "app",
    params: z.object({ provider: z.enum(["claude", "codex"]), refresh: z.boolean().optional() }),
    result: z.looseObject({
      accounts: z.record(
        z.string(),
        z.looseObject({
          status: z.looseObject({ tone: z.string(), label: z.string(), detail: z.string().optional() }),
          updatedAt: z.number(),
          stale: z.boolean(),
          meters: z.array(
            z.looseObject({
              title: z.string(),
              usedPercent: z.number(),
              percent: z.number(),
              label: z.string(),
              reset: z.string(),
            }),
          ),
        }),
      ),
    }),
  }),

  // Sessions
  "session.configure": method({ class: "control", transport: "app", params: SessionConfigureParamsSchema, result: SessionAck }),
  "session.start": method({
    class: "param", // control; with `target` only while "Remote cloud start" is on
    transport: "app",
    params: SessionStartParamsSchema,
    result: SessionAck,
  }),
  "session.resumeUsage": method({
    class: "control",
    transport: "app",
    params: z.object({
      conversationId: ConversationId,
      token: z.string(),
      /** Consent to wake a stopped cloud instance, as for `conversation.send` (needed only for a cloud session). */
      wake: z.literal(true).optional(),
    }),
    result: SessionAck,
  }),
  "session.resumeUsageAtReset": method({
    class: "control",
    transport: "app",
    params: z.object({
      conversationId: ConversationId,
      token: z.string(),
      enabled: z.boolean(),
      /** Consent to wake a stopped cloud instance, as for `conversation.send` (needed only for a cloud session). */
      wake: z.literal(true).optional(),
    }),
    result: SessionAck,
  }),
  "session.answerQuestion": method({
    class: "control",
    transport: "app",
    params: z.object({ conversationId: ConversationId, requestId: z.number().int().nonnegative(), reply: QuestionReplySchema }),
    result: SessionAck,
  }),
  "session.keepQuestionOpen": method({
    class: "control",
    transport: "app",
    params: z.object({ conversationId: ConversationId, requestId: z.number().int().nonnegative() }),
    result: SessionAck,
  }),
  "session.answerApproval": method({
    class: "control",
    transport: "app",
    // Params are drafted here; WS-T and WS-D2 extend them under X-01.
    params: z.object({
      conversationId: ConversationId,
      // The id of the request as the desktop sent it in `approvals`: always a string.
      requestId: z.string().min(1).max(128),
      decision: z.enum(["allow", "deny"]),
    }),
    result: SessionAck,
  }),
  "session.cancel": method({ class: "control", transport: "app", params: z.object({ conversationId: ConversationId }), result: SessionAck }),
  "session.rename": method({
    class: "control",
    transport: "app",
    params: z.object({ conversationId: ConversationId, title: z.string().trim().min(1).max(200) }),
    result: SessionAck,
  }),
  "session.archive": method({
    class: "control",
    transport: "app",
    /** A cloud session needs `cloud: "keep"` or `"stop"` (architecture.md 6.6). */
    params: z.object({ conversationId: ConversationId, cloud: z.enum(["keep", "stop"]).optional() }),
    result: SessionAck,
  }),
  "session.delete": method({ class: "control", transport: "app", params: z.object({ conversationId: ConversationId }), result: SessionAck }),
  /**
   * "New session with summary": a new conversation on the same provider and model that starts from the brief of this one (the
   * desktop's own handoff). It sends nothing and leaves this one as it is. `sessionId` of the answer is the new conversation.
   * Refused while a turn runs, for a Mono's chat and for a cloud session.
   */
  "sessions.handoff": method({ class: "control", transport: "app", params: z.object({ conversationId: ConversationId }), result: z.looseObject({ sessionId: z.string() }) }),

  // Session folders (control): the sidebar's own folder edits, for sessions of one shared project.
  "folder.create": method({
    class: "control",
    transport: "app",
    params: z.object({
      projectId: ProjectId,
      /** The sessions to put in the new folder; they leave their old folders. */
      conversationIds: z.array(ConversationId).min(1).max(FOLDER_CREATE_MAX),
      name: z.string().trim().min(1).max(FOLDER_NAME_MAX).optional(),
    }),
    result: z.looseObject({ folderId: z.string() }),
  }),
  "folder.rename": method({
    class: "control",
    transport: "app",
    params: z.object({ projectId: ProjectId, folderId: z.string().min(1).max(256), name: z.string().trim().min(1).max(FOLDER_NAME_MAX) }),
    result: z.looseObject({ folderId: z.string() }),
  }),
  "folder.move": method({
    class: "control",
    transport: "app",
    /** `folderId: null` takes the session out of its folder. */
    params: z.object({ projectId: ProjectId, conversationId: ConversationId, folderId: z.string().min(1).max(256).nullable() }),
    result: z.looseObject({ folderId: z.string().nullable() }),
  }),
  "folder.delete": method({
    class: "control",
    transport: "app",
    /** Ungroups: the folder goes and its sessions return to the list. */
    params: z.object({ projectId: ProjectId, folderId: z.string().min(1).max(256) }),
    result: z.looseObject({ folderId: z.string() }),
  }),

  // Projects
  "project.changes": method({
    class: "read",
    transport: "app",
    params: z.object(ProjectScope),
    result: z.looseObject({
      branch: z.string(),
      files: z.array(
        z.looseObject({
          relative: z.string(),
          status: z.enum(["modified", "added", "deleted", "untracked"]),
          additions: z.number(),
          deletions: z.number(),
          staged: z.boolean().optional(),
          unstaged: z.boolean().optional(),
          lines: z.array(
            z.looseObject({
              kind: z.enum(["add", "del", "context", "hunk"]),
              text: z.string(),
              oldNumber: z.number().nullable(),
              newNumber: z.number().nullable(),
              runs: z.array(z.tuple([z.string(), z.number()])).optional(),
            }),
          ),
          palette: z.array(z.string()).optional(),
        }),
      ),
      worktreePath: z.string().optional(),
    }),
  }),
  "project.worktrees": method({
    class: "read",
    transport: "app",
    params: z.object({ projectId: ProjectId }),
    result: z.looseObject({ worktrees: z.array(z.looseObject({ path: z.string(), name: z.string() })) }),
  }),
  "project.files": method({
    class: "read",
    transport: "app",
    params: z.object({ ...ProjectScope, path: z.string().optional() }),
    result: z.looseObject({
      entries: z.array(z.looseObject({ name: z.string(), isDir: z.boolean(), ignored: z.boolean() })),
    }),
  }),
  "project.file": method({
    class: "read",
    transport: "app",
    params: z.object({ ...ProjectScope, path: z.string() }),
    result: z.looseObject({
      path: z.string().optional(),
      text: z.string(),
      truncated: z.boolean(),
      highlighted: z.looseObject({ palette: z.array(z.string()), lines: z.array(z.array(z.tuple([z.string(), z.number()]))) }).optional(),
      highlightJob: z.string().optional(),
    }),
  }),
  /**
   * A file an assistant message of the conversation mentions (chat.mentionedFile, capability `mentionedFiles`). The
   * desktop serves it only when the path is mentioned in an assistant message and is not on the deny list; outside the
   * device's projects it also needs a completed tool call that names it (a file tool; since capability
   * `mentionedFiles2` also a shell command or its output, or a subagent's output) or, for a session and not a Mono, a
   * file changed after the conversation began inside the session's own folder. Large
   * files come in pages (`nextOffset`); `asset` asks for an image an html or markdown file refers to.
   */
  "chat.mentionedFile": method({
    class: "read",
    transport: "app",
    params: z.object({
      conversationId: ConversationId,
      path: z.string().min(1).max(1024),
      asset: z.string().min(1).max(1024).optional(),
      offset: z.number().int().min(0).optional(),
      /** Answer an html or markdown file as its raw utf8 source (kind "text"), for a jump to a line. */
      source: z.boolean().optional(),
    }),
    result: z.looseObject({
      path: z.string(),
      name: z.string(),
      size: z.number().int().min(0),
      kind: z.enum(["text", "markdown", "html", "image", "binary"]),
      mime: z.string().optional(),
      encoding: z.enum(["utf8", "base64", "none"]),
      data: z.string(),
      offset: z.number().int().min(0),
      total: z.number().int().min(0),
      nextOffset: z.number().int().min(0).optional(),
      assets: z.array(z.string()).optional(),
      project: z.looseObject({ projectId: z.string(), path: z.string() }).optional(),
    }),
  }),
  /**
   * Opens a file through an end-to-end encrypted object in R2 (capability `fileTransfer`). The desktop decides (a Control
   * device may open any readable file, a read-only device only files of its shared projects, the deny-list for both),
   * hashes the content, stores it sealed (AES-256-GCM in `chunkBytes` chunks, see web/docs/security.md "File transfers")
   * when the server does not hold it yet, and answers with the object name and the key. The device downloads
   * `GET /api/transfers/:desktopId/:object?device=ID` and decrypts in the browser. `asset` asks for an image an html or
   * markdown file lists in `assets`; an html file is answered as its sanitized document, as for `chat.mentionedFile`.
   * A video or sound file is `kind: "binary"` with its own `mime` (video/mp4, video/quicktime, video/webm, audio/mpeg,
   * audio/mp4, audio/aac, audio/wav, audio/ogg, audio/flac); an older desktop answers `application/octet-stream`.
   * `conversationId` is only needed for a relative `path`.
   */
  "file.prepare": method({
    class: "read",
    transport: "app",
    params: z.object({
      conversationId: ConversationId.optional(),
      path: z.string().min(1).max(1024),
      asset: z.string().min(1).max(1024).optional(),
      /** Answer an html or markdown file as its raw text (kind "text"), for a jump to a line. */
      source: z.boolean().optional(),
    }),
    result: z.looseObject({
      path: z.string(),
      name: z.string(),
      kind: z.enum(["text", "markdown", "html", "image", "binary"]),
      mime: z.string(),
      /** Bytes of the plaintext (of the sanitized document for html). */
      size: z.number().int().min(0),
      /** Lowercase hex SHA-256 of the plaintext. */
      hash: z.string().regex(/^[0-9a-f]{64}$/),
      /** `<hash>.<keyId>`: the name of the object under this desktop. */
      object: z.string().regex(/^[0-9a-f]{64}\.[0-9a-f]{16}$/),
      /** Base64 of the 32 byte AES key and of the 8 byte nonce prefix. */
      key: z.string().length(44),
      nonce: z.string().length(12),
      chunkBytes: z.number().int().positive(),
      /** The server already held the object: nothing was uploaded for this call. */
      reused: z.boolean(),
      assets: z.array(z.string()).optional(),
      project: z.looseObject({ projectId: z.string(), path: z.string() }).optional(),
    }),
  }),
  "project.search": method({
    class: "read",
    transport: "app",
    params: z.object({ ...ProjectScope, query: z.string() }),
    result: z.looseObject({ results: z.array(z.looseObject({ path: z.string(), name: z.string() })) }),
  }),
  // Phones only: the web renders highlights itself (shiki) and gets `unsupported`.
  "project.fileHighlight": method({
    class: "unsupportedWeb",
    transport: "app",
    params: z.object({ job: z.string(), from: z.number().int().min(0).optional() }),
    result: z.looseObject({ palette: z.array(z.string()), lines: z.array(z.unknown()), done: z.boolean() }),
  }),
  "project.git": method({
    class: "read",
    transport: "app",
    params: z.object(ProjectScope),
    result: z.looseObject({
      branch: z.string(),
      /** No branch is checked out (`branch` is then the commit). Older desktops leave it out. */
      detached: z.boolean().optional(),
      /** The commit HEAD names; null before the first one. Older desktops leave it out. */
      head: z.string().nullable().optional(),
      files: z.number(),
      remote: z.boolean(),
      /** Name of the git remote the desktop uses (for example `origin`); an empty string when there is no remote. */
      remoteName: z.string().optional(),
      upstream: z.boolean(),
      defaultBranch: z.string(),
      ahead: z.number(),
      behind: z.number(),
      aheadOfDefault: z.number().optional(),
      pr: z.looseObject({ number: z.number(), url: z.string() }).nullable().optional(),
    }),
  }),
  "project.gitAction": method({
    class: "param", // control for stage, unstage, generate and a commit that does not push; denied for sync, pr and a pushing commit unless "Remote push in Git" is on
    transport: "app",
    params: GitActionParamsSchema,
    result: z.looseObject({ message: z.string().optional(), url: z.string().optional() }),
  }),

  // A control event of an inline visual. The desktop runs it in this device's own sandbox copy of the visual and
  // answers the tree that follows; `reset: true` says the handler was stale and `tree` is the first render again.
  "visual.dispatch": method({
    class: "read", // confined to this device's private sandbox copy: nothing on the desktop or another device changes
    transport: "app",
    params: z.strictObject({
      conversationId: z.string().min(1).max(256),
      turnId: z.string().min(1).max(64).optional(),
      itemId: z.string().min(1).max(64), // the desktop checks the shape of its own ids
      documentId: z.string().min(1).max(96), // the visual document of the snapshot item: the row must still hold it
      handler: z.string().min(1).max(64),
      value: VisualEventValue,
    }),
    result: z.looseObject({ tree: z.unknown(), reset: z.boolean() }),
  }),

  // Monos
  "mono.document": method({
    class: "read",
    transport: "app",
    params: z.object({ documentId: z.string().min(1) }),
    result: Open,
  }),
  "mono.profile": method({ class: "read", transport: "app", params: z.object({ monoId: z.string().min(1) }), result: MonoProfileResultSchema }),
  "mono.browserApprovals": method({
    class: "read",
    transport: "app",
    params: z.object({ monoId: z.string().min(1).max(256) }),
    result: BrowserApprovalsResultSchema,
  }),
  "mono.answerBrowserApproval": method({
    class: "control",
    transport: "app",
    params: z.object({
      monoId: z.string().min(1).max(256),
      approvalId: z.string().min(1).max(128),
      decision: z.enum(["allowOnce", "allowConversation", "deny"]),
    }),
    result: z.looseObject({ ok: z.literal(true) }),
  }),
  // A Mono's browser settings (Control). The setting, the Ardia profiles the desktop knows (ids and names, never a
  // path), whether raising is allowed from the web, and the Full auto warning the desktop shows.
  "mono.browserSettings": method({
    class: "control",
    transport: "app",
    params: z.object({ monoId: z.string().min(1).max(256) }),
    result: MonoBrowserSettingsResultSchema,
  }),
  // Lowering (off, a lower level, a blocked site, a narrower allowed list) needs Control only. Raising (on, a profile,
  // a higher level, unblocking or allowing a site) also needs a single-use `ticket` minted after a passkey re-auth (no
  // desktop opt-in); Full auto also needs `confirmFullAuto`. Any other key is refused.
  "mono.browserUpdate": method({
    class: "control",
    transport: "app",
    params: z.strictObject({
      monoId: z.string().min(1).max(256),
      enabled: z.boolean().optional(),
      profileId: z.string().min(1).max(64).optional(),
      // The whole list from now on (capability `monoBrowserProfiles`); `profileId` beside it names the default.
      allowedProfileIds: z.array(z.string().min(1).max(64)).min(1).max(32).optional(),
      trust: BrowserTrustSchema.optional(),
      addBlocked: z.array(z.string().min(1).max(512)).max(16).optional(),
      removeBlocked: z.array(z.string().min(1).max(512)).max(16).optional(),
      addAllowed: z.array(z.string().min(1).max(512)).max(16).optional(),
      removeAllowed: z.array(z.string().min(1).max(512)).max(16).optional(),
      confirmFullAuto: z.boolean().optional(),
      ticket: z.string().min(1).max(4096).optional(),
    }),
    result: MonoBrowserSettingsResultSchema,
  }),
  "mono.emoji": method({
    class: "read",
    transport: "app",
    params: z.object({ monoId: z.string().min(1).max(256), hash: MonoEmojiHash }),
    result: z.looseObject({ hash: z.string(), mime: MonoEmojiMime, encoding: z.literal("base64"), data: z.string() }),
  }),
  "mono.file": method({
    class: "read",
    transport: "app",
    params: z.object({ monoId: z.string().min(1), file: MonoFile }),
    result: z.looseObject({ text: z.string(), hash: z.string() }),
  }),
  // A Mono's task board: the work state it tracks (open PRs, waiting for CI or review, waiting for the user's
  // decision), apart from Today. Read lists every open item and the newest closed ones; the update is the user's
  // change to one item (done, reopen, delete, priority, or a note for the Mono). Items are never deleted from the
  // desktop's event log; a delete hides the item everywhere.
  "mono.board": method({
    class: "read",
    transport: "app",
    params: z.object({ monoId: z.string().min(1).max(256) }),
    result: MonoBoardSchema,
  }),
  "mono.boardUpdate": method({
    class: "control",
    transport: "app",
    params: z.object({
      monoId: z.string().min(1).max(256),
      id: z.string().min(1).max(64),
      action: z.enum(["done", "reopen", "delete", "priority", "note"]),
      priority: MonoBoardPriority.optional(),
      body: z.string().max(2000).optional(),
    }),
    result: MonoBoardSchema,
  }),
  // A selected Mono's audit trail, read only (see MonoActionLogSchema).
  "mono.actionLog": method({
    class: "read",
    transport: "app",
    params: z.object({
      monoId: z.string().min(1).max(256),
      class: z.string().min(1).max(32).optional(),
      outcome: MonoActionOutcomeSchema.optional(),
      before: z.number().int().positive().optional(),
      limit: z.number().int().positive().max(200).optional(),
    }),
    result: MonoActionLogSchema,
  }),
  // Runs one of a selected Mono's actions: its prompt goes to the Mono's chat as the user's message.
  "mono.runAction": method({
    class: "control",
    transport: "app",
    params: z.object({ monoId: z.string().min(1).max(256), actionId: z.string().min(1).max(64) }),
    result: z.looseObject({ queued: z.literal(true), messageId: z.string() }),
  }),
  "mono.create": method({ class: "control", transport: "app", params: Empty, result: z.looseObject({ monoId: z.string() }) }),
  "mono.update": method({
    class: "control",
    transport: "app",
    params: z.object({
      monoId: z.string().min(1),
      name: z.string().max(40).optional(),
      mascot: z.string().optional(),
      color: z.string().regex(/^#?[0-9a-fA-F]{6}$/).optional(),
      subsessions: MonoSubsessions.nullable().optional(),
      // Off (0) or an interval of the desktop's settings; any other value is refused there.
      heartbeatMinutes: z.union([z.literal(0), z.literal(15), z.literal(30), z.literal(60), z.literal(120)]).optional(),
      // Whether other Monos may message this one (`monos.send`).
      acceptPeerMessages: z.boolean().optional(),
      addProject: z.string().optional(),
      removeProject: z.string().optional(),
    }),
    result: Json,
  }),
  // `mono.saveFile` is denied for web in v1 (security.md 7): hidden in the UI.
  "mono.saveFile": method({
    class: "denied",
    transport: "app",
    params: z.object({ monoId: z.string().min(1), file: MonoFile, text: z.string(), expectedHash: z.string().optional() }),
    result: z.looseObject({ hash: z.string() }),
  }),
  // A web device must send a single-use `ticket` (minted by the Worker after a passkey re-auth); the desktop answers
  // `fresh_required` without a valid one. `deleteFiles: false` keeps the provider session files.
  "mono.reset": method({
    class: "control",
    transport: "app",
    params: z.object({
      monoId: z.string().min(1).max(256),
      ticket: z.string().min(1).max(4096).optional(),
      deleteFiles: z.boolean().optional(),
    }),
    result: Json,
  }),
  // Takes the Mono off the desktop's list, like the desktop's own Delete. A web device must send a single-use `ticket`
  // minted for `"delete:" + monoId` (not for the bare id, which is a reset ticket). The web app has no button for it.
  "mono.delete": method({
    class: "control",
    transport: "app",
    params: z.object({ monoId: z.string().min(1).max(249), ticket: z.string().min(1).max(4096).optional() }),
    result: Json,
  }),

  // The shared vault (one for the whole app, not per Mono). Monos type its values into pages without seeing them. Every
  // call needs Control; the list never carries a value. `vault.reveal`, `vault.remove` and a `vault.update` that changes
  // `origin` or `value` also need a single-use passkey `ticket` (scope `vault`, the same ticket flow as a raise of
  // `mono.browserUpdate`); a phone has none and is refused.
  "vault.list": method({
    class: "control",
    transport: "app",
    params: Empty,
    result: z.looseObject({ entries: z.array(VaultEntrySchema).max(VAULT_MAX_ENTRIES) }),
  }),
  "vault.add": method({
    class: "control",
    transport: "app",
    params: z.strictObject({ name: VaultName, value: VaultValue, origin: VaultOrigin.optional(), username: VaultUsername.optional(), note: VaultNote.optional() }),
    result: z.looseObject({ added: VaultEntrySchema }),
  }),
  "vault.update": method({
    class: "control",
    transport: "app",
    params: z.strictObject({
      /** The entry's name or id. */
      name: VaultName,
      newName: VaultName.optional(),
      value: VaultValue.optional(),
      origin: VaultOrigin.optional(),
      username: VaultUsername.optional(),
      note: VaultNote.optional(),
      /** Needed when `origin` or `value` is set. */
      ticket: z.string().min(1).max(4096).optional(),
    }),
    result: z.looseObject({ updated: VaultEntrySchema }),
  }),
  "vault.remove": method({
    class: "control",
    transport: "app",
    params: z.strictObject({ name: VaultName, ticket: z.string().min(1).max(4096).optional() }),
    result: z.looseObject({ removed: VaultEntrySchema }),
  }),
  "vault.reveal": method({
    class: "control",
    transport: "app",
    params: z.strictObject({ name: VaultName, ticket: z.string().min(1).max(4096).optional() }),
    result: z.looseObject({ value: z.string() }),
  }),

  // The Chief (a special Mono that proposes commands). Send needs Control AND the desktop toggle "Allow Send from the web".
  "chief.profile": method({ class: "read", transport: "app", params: Empty, result: ChiefProfileResultSchema }),
  "chief.proposals": method({ class: "read", transport: "app", params: Empty, result: ChiefProposalsResultSchema }),
  // Read only list of the machines linked to this desktop, from its cache. An older desktop answers "unsupported".
  // Read only: the desktop's CPU, memory and heavy session processes. Nothing can be stopped from the web.
  "host.health": method({ class: "read", transport: "app", params: Empty, result: HostHealthResultSchema }),
  "chief.machines": method({ class: "read", transport: "app", params: Empty, result: ChiefMachinesResultSchema }),
  // A Control device may change only the Chief's look and its own model and notify setting. Everything else (enabled,
  // harness, account, allowWebSend, soul) is refused by the schema, so a remote device cannot widen its own power.
  "chief.update": method({
    class: "control",
    transport: "app",
    params: z
      .strictObject({
        name: z.string().max(200).refine((value) => value.trim().length >= 1 && value.trim().length <= 40, "Name must be 1 to 40 characters").optional(),
        mascot: z.string().min(1).max(64).optional(),
        /** `null` resets to the mascot's emoji. */
        emoji: z.string().min(1).max(64).nullable().optional(),
        color: z.string().regex(/^#?[0-9a-fA-F]{6}$/, "Color must be #rrggbb").optional(),
        /** `null`: the app default. */
        model: z.string().min(1).max(256).nullable().optional(),
        effort: z.string().min(1).max(64).nullable().optional(),
        notifyOnDelivery: z.boolean().optional(),
      })
      .refine((value) => Object.keys(value).length > 0, "At least one field is required"),
    result: ChiefProfileResultSchema,
  }),
  "chief.proposal.send": method({
    class: "control",
    transport: "app",
    params: z.object({
      proposalId: z.string().min(1).max(64),
      /** The text the device showed when the owner clicked Send. The desktop refuses a Send whose stored text differs. */
      expectedInstruction: z.string().min(1).max(MAX_MESSAGE_CHARS),
      /** An edit sent with the click, replacing the text. */
      instruction: z.string().max(MAX_MESSAGE_CHARS).optional(),
    }),
    result: ChiefProposalResultSchema,
  }),
  "chief.proposal.edit": method({
    class: "control",
    transport: "app",
    params: z.object({ proposalId: z.string().min(1).max(64), instruction: z.string().min(1).max(MAX_MESSAGE_CHARS) }),
    result: ChiefProposalResultSchema,
  }),
  "chief.proposal.cancel": method({
    class: "control",
    transport: "app",
    params: z.object({ proposalId: z.string().min(1).max(64) }),
    result: ChiefProposalResultSchema,
  }),

  // Answered in core (host)
  "workspace.list": method({ class: "read", transport: "host", params: Empty, result: WorkspaceListResultSchema }),
  "sessions.list": method({
    class: "read",
    transport: "host",
    params: SessionsListParamsSchema,
    result: z.looseObject({ sessions: z.array(SessionCardSchema), hasMore: z.boolean() }),
  }),
  "device.leave": method({ class: "read", transport: "host", params: Empty, result: Json }),
  /** Expo push tokens: not applicable on web (Web Push is held by the Worker). */
  "device.push": method({ class: "unsupportedWeb", transport: "host", params: Open, result: Json }),
  /** The Noise-based pairing replaces it; only the QUIC phone invitation still uses it. */
  "device.enroll": method({ class: "denied", transport: "host", quicOnly: true, params: Open, result: Json }),
  "device.selection": method({
    class: "param", // always read: the desktop enforces narrow vs widen and the device kind inside the handler
    transport: "host",
    /**
     * Empty params read the selection. `projects` / `monos` set it (ids; null = all, including new ones),
     * `addProjects` / `addMonos` add refs from `available`, `ticket` is the single-use proof of a passkey re-auth
     * (needed only when the change widens).
     */
    params: z.object({
      projects: z.array(z.string()).nullable().optional(),
      monos: z.array(z.string()).nullable().optional(),
      addProjects: z.array(z.string().max(64)).max(1000).optional(),
      addMonos: z.array(z.string().max(64)).max(1000).optional(),
      ticket: z.string().max(256).optional(),
    }),
    result: DeviceSelectionSchema,
  }),

  // A web device approves or denies another device of the same account that waits for confirmation on this desktop
  // (security.md "Approving a device from the web"). Each call spends a single-use `ticket` the Worker minted for exactly
  // this decision (`confirm` only after a fresh passkey re-auth). A confirmed device gets Read and the approver's own
  // selection, never Control; the desktop stays the authority and can revoke it. Any confirmed device may ask: the
  // host refuses itself, a device that is not waiting, and a ticket that is missing, spent, expired or for another decision.
  "device.confirm": method({
    class: "read",
    transport: "host",
    params: z.object({ deviceId: z.string().min(1).max(256), ticket: z.string().min(1).max(4096) }),
    result: Json,
  }),
  "device.deny": method({
    class: "read",
    transport: "host",
    params: z.object({ deviceId: z.string().min(1).max(256), ticket: z.string().min(1).max(4096) }),
    result: Json,
  }),

  // Cloud (architecture.md 6.6)
  "cloud.instances": method({ class: "read", transport: "app", params: Empty, result: CloudInstancesResultSchema }),
  "cloud.startOptions": method({
    class: "read",
    transport: "app",
    params: z.object({ projectId: ProjectId }),
    result: CloudStartOptionsResultSchema,
  }),
  "cloud.stop": method({
    class: "control",
    transport: "app",
    params: CloudStopParamsSchema,
    /**
     * `stopped: true` only means requested. `state` is what is known: `stopped`, or `stopping` while it goes on (then
     * `stopReport` and `stopError` of `cloud.instances` follow it). `warning` names interrupted busy sessions.
     */
    result: z.looseObject({ stopped: z.boolean(), state: z.string().optional(), warning: z.string().optional() }),
  }),
  "cloud.resume": method({
    class: "control",
    transport: "app",
    params: SessionIdParams,
    /** Answers at once; progress arrives as `cloud` fields in the watch frame. */
    result: z.looseObject({ accepted: z.boolean() }),
  }),
  "cloud.retryStart": method({ class: "control", transport: "app", params: SessionIdParams, result: Json }),
  "cloud.keepRunning": method({ class: "control", transport: "app", params: SessionIdParams, result: Json }),
  "cloud.moveToCloud": method({
    class: "control", // only while "Remote cloud start" and "Remote push in Git" are on
    transport: "app",
    params: z.object({ sessionId: z.string().min(1), target: SessionStartTargetSchema.optional() }),
    result: Json,
  }),
  "cloud.moveToLocal": method({ class: "control", transport: "app", params: SessionIdParams, result: Json }),
  "cloud.cancelMove": method({ class: "control", transport: "app", params: SessionIdParams, result: Json }),

  // Workflows (capability `workflows`): read-only list and runs. A device sees a workflow only when it sees
  // every project the workflow uses; a run's sessions are listed only where the session rules allow them.
  "workflows.list": method({ class: "read", transport: "app", params: Empty, result: WorkflowsListResultSchema }),
  "workflows.runs": method({
    class: "read",
    transport: "app",
    params: z.object({ workflowId: z.string().min(1) }),
    result: WorkflowsRunsResultSchema,
  }),

  // Desktop app update (remote update and restart)
  "desktop.updateStatus": method({
    class: "read",
    transport: "app",
    params: Empty,
    /** `latest` equals `current` when up to date. `error` is set when the update feed could not be read. */
    result: z.looseObject({
      current: z.string(),
      latest: z.string(),
      updateAvailable: z.boolean(),
      notes: z.string(),
      runningSessions: z.array(z.object({ id: z.string(), title: z.string() })),
      error: z.string().optional(),
      /** The desktop's message for an update that failed before the restart; present until the next install request starts. */
      lastFailure: z.string().optional(),
    }),
  }),
  "desktop.update": method({
    class: "control",
    transport: "app",
    params: z.object({ confirm: z.boolean().optional() }),
    /** `confirmation_required` does nothing; `updating` is answered before the download, install and relaunch. */
    result: z.looseObject({
      status: z.enum(["updating", "confirmation_required", "up_to_date"]),
      from: z.string().optional(),
      to: z.string().optional(),
      current: z.string().optional(),
      runningSessions: z.array(z.object({ id: z.string(), title: z.string() })).optional(),
      message: z.string().optional(),
    }),
  }),

  // Web terminal (security.md "Terminal"): class `terminal`, answered in core (host). `terminal.read` is a long poll.
  "terminal.open": method({ class: "terminal", transport: "host", params: TerminalOpenParamsSchema, result: TerminalOpenResultSchema }),
  "terminal.read": method({ class: "terminal", transport: "host", params: TerminalReadParamsSchema, result: TerminalReadResultSchema }),
  "terminal.write": method({ class: "terminal", transport: "host", params: TerminalWriteParamsSchema, result: Open }),
  "terminal.resize": method({ class: "terminal", transport: "host", params: TerminalResizeParamsSchema, result: Open }),
  "terminal.close": method({ class: "terminal", transport: "host", params: TerminalCloseParamsSchema, result: Open }),

  // Cloud settings (Settings > Cloud of the desktop, minus everything that carries a secret).
  // No method here accepts or returns a token, a PAT or a password: adding or replacing a Docker
  // account, checking a token and the GitHub sign-in stay on the desktop (security.md, T21).
  "cloudSettings.get": method({ class: "read", transport: "app", params: Empty, result: CloudSettingsStateSchema }),
  "cloudSettings.update": method({
    class: "control",
    transport: "app",
    // Strict: an unknown key is refused by the desktop with `forbidden`.
    params: z.strictObject({
      copyClaudeSetup: z.boolean().optional(),
      copyInstructions: z.boolean().optional(),
      acknowledgeNotice: z.boolean().optional(),
      projectId: z.string().optional(),
      defaultBackend: z.enum(["codespace", "sandbox"]).optional(),
      dockerAccount: z.string().nullable().optional(),
      codespace: z
        .strictObject({
          baseRef: z.string().optional(),
          devcontainerPath: z.string().optional(),
          machine: z.string().nullable().optional(),
          idleTimeoutMinutes: z.number().int().optional(),
        })
        .optional(),
    }),
    result: CloudSettingsStateSchema,
  }),
  "cloudSettings.removePlan": method({
    class: "control",
    transport: "app",
    params: z.strictObject({ accountId: z.string() }),
    result: CloudRemovalPlanSchema,
  }),
  "cloudSettings.removeAccount": method({
    class: "control",
    transport: "app",
    params: z.strictObject({ accountId: z.string(), planId: z.string(), deleteSandboxes: z.boolean() }),
    result: z.union([
      z.looseObject({
        outcome: z.literal("done"),
        deleted: z.array(z.string()),
        forgotten: z.number(),
        projectsReset: z.number(),
      }),
      z.looseObject({ outcome: z.literal("changed"), plan: CloudRemovalPlanSchema }),
    ]),
  }),
} as const;

export type MethodName = keyof typeof METHODS;
export type ParamsOf<M extends MethodName> = z.input<(typeof METHODS)[M]["params"]>;
export type ResultOf<M extends MethodName> = z.output<(typeof METHODS)[M]["result"]>;

export function isMethodName(name: string): name is MethodName {
  return Object.hasOwn(METHODS, name);
}

/** Entries of the table with their names, sorted by name. */
export const METHOD_LIST: readonly { name: MethodName; def: MethodDef }[] = (Object.keys(METHODS) as MethodName[])
  .sort()
  .map((name) => ({ name, def: METHODS[name] }));

// --- Classification (architecture.md 7.1) ---

/** What a call needs after the params are known. */
export type ResolvedClass = "read" | "control" | "denied" | "unsupportedWeb" | "terminal";

/** Desktop toggles that open denied paths (default off). */
export interface ClassifyFlags {
  /** "Remote push in Git". */
  remoteGitPush?: boolean;
  /** "Remote cloud start". */
  remoteCloudStart?: boolean;
}

const GIT_CONTROL_ACTIONS: ReadonlySet<string> = new Set(["stage", "unstage", "stageAll", "unstageAll", "generate"]);

function record(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null ? (value as Record<string, unknown>) : {};
}

/**
 * Resolves the permission class of a call. `param` methods look at `params`; fixed
 * classes are returned as they are, except that `full-access` in `session.start`, `full-access` in
 * `session.configure` other than a confirmed, ticketed Mono chat, and the toggle-gated cloud moves are `denied`. Unknown methods
 * return `"unknown"` (the desktop answers `Unsupported mobile operation`).
 */
export function classify(name: string, params: unknown = {}, flags: ClassifyFlags = {}): ResolvedClass | "unknown" {
  if (!isMethodName(name)) return "unknown";
  const p = record(params);
  switch (name) {
    case "accounts.usage":
      return p.refresh === true ? "control" : "read";
    case "device.selection":
      // Narrow vs widen, read vs control device and phone vs web are decided by the desktop's selection handler.
      return "read";
    case "project.gitAction": {
      const action = p.action;
      if (typeof action !== "string") return "denied";
      if (GIT_CONTROL_ACTIONS.has(action)) return "control";
      if (action === "commit") {
        const pushes = p.push === true || p.createPr === true;
        return pushes && !flags.remoteGitPush ? "denied" : "control";
      }
      if (action === "sync" || action === "pr") return flags.remoteGitPush ? "control" : "denied";
      return "denied";
    }
    case "session.start":
      if (p.runtimeMode === "full-access") return "denied";
      if (p.target !== undefined && p.target !== null) return flags.remoteCloudStart ? "control" : "denied";
      return "control";
    case "session.configure":
      // Full access only on a Mono's own chat, with the warning confirmed and a passkey ticket (the desktop checks it).
      if (p.runtimeMode !== "full-access") return "control";
      return isMonoFullAccess(p) ? "control" : "denied";
    case "cloud.moveToCloud":
    case "cloud.moveToLocal":
    case "cloud.cancelMove":
      return flags.remoteCloudStart && flags.remoteGitPush ? "control" : "denied";
    default: {
      const cls = METHODS[name].class;
      // `param` entries are all handled above.
      return cls === "param" ? "denied" : cls;
    }
  }
}
