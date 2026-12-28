// Canned data for the mock desktop. Everything here is obviously fake: no real names,
// paths, tokens or hosts. `FIXTURE_HANDLERS` has one handler per method of
// `@monoptah/protocol` (the type is a `Record<MethodName, ...>`, so a method added to the
// protocol fails the typecheck until it is served here, and a test walks methods.json).
//
// The data lives in a `MockWorld` that handlers read and change. A change of a
// conversation notifies its watchers, which turn it into watch frames that carry the
// `cloud` and `approvals` fields on change only (architecture.md 6.6). Time-consuming
// things (a cloud start that takes minutes) are scripted steps that a test, or the
// `autoAdvanceMs` timer of the mock desktop, advances one at a time.
import {
  STARTUP_STEP_IDS,
  MOVE_STEP_IDS,
  type Approval,
  type ChiefMachine,
  type ChiefProposal,
  type CloudField,
  type CompactWindow,
  type DesktopErrorCode,
  type MethodName,
  type ResultOf,
  type SessionCard,
  type SlashCommand,
  type Turn,
  type UsageLimit,
  type WatchFrame,
} from "@monoptah/protocol";
import type { METHODS } from "@monoptah/protocol";
import { MockTerminals } from "./terminal.ts";
import { MENTION_MESSAGE, MentionError, mentionedFile } from "./mentioned.ts";
import { MockTransfers } from "./transfer.ts";
import { CloudRefusal, MockCloudSettings } from "./cloudSettings.ts";
import { MockVisual } from "./visual.ts";
import { workflowRuns, workflowsList } from "./workflows.ts";
import type { z } from "zod";

/** Time used by default so fixtures are deterministic. */
export const FIXTURE_NOW = 1_700_000_000_000;

/** An error the desktop answers as `{ok: false, error, code}`. */
export class FixtureError extends Error {
  readonly code: DesktopErrorCode | undefined;
  constructor(message: string, code?: DesktopErrorCode) {
    super(message);
    this.name = "FixtureError";
    this.code = code;
  }
}

export interface MockDevice {
  /** Lowercase hex SHA-256 of the device static key. */
  fingerprint: string;
  /** `pending`: unknown or not yet confirmed. `revoked`: BYE on the next handshake. */
  status: "confirmed" | "pending" | "revoked";
  permission: "read" | "control";
  name?: string;
  /** Project and Mono ids the device may see; `null` means all (architecture.md 7.1). */
  selection: { projects: string[] | null; monos: string[] | null };
  /** "Allow web terminal" of this device on the desktop. Default on in the mock (a Control device); false answers `disabled` and hides the capability. */
  terminal?: boolean;
}

export interface SlashState {
  /** Plan, operator or orchestrator while one is on. */
  mode: string | null;
  draft: string | null;
  sideQuestions: string[];
  compactions: number;
}

export interface WorldCapabilities {
  approvals: boolean;
  cloud: boolean;
}

type Target = { kind: "local" | "remote" | "codespace" | "sandbox"; instance?: string };

interface SessionRecord {
  id: string;
  projectId: string;
  title: string;
  harness: string;
  model: string;
  branch: string;
  updatedAt: number;
  busy: boolean;
  waiting?: "approval" | "question";
  target: Target;
  cloudState?: CloudField["state"];
  startup?: { step: (typeof STARTUP_STEP_IDS)[number]; error?: string };
  cloud?: CloudField;
  turns: Turn[];
  approvals: Approval[];
  /** The usage limit the conversation waits on (a test sets it); resumed through `session.resumeUsage`. */
  usageLimit?: UsageLimit | null;
  /** The context meter of an open conversation: only a session that has one reports it and the compact window. */
  context?: { used: number; window: number };
  /** The conversation's own compact window pick (`session.configure`); none means the default, 400K. */
  compactWindow?: CompactWindow;
  /** Text of a `conversation.send` that woke the instance and waits for it. */
  pendingSend: string | null;
  script: (() => void)[];
}

/** A session folder as the desktop keeps it: `sessionIds` in order, newest folder first in `MockWorld.folders`. */
export interface FolderRecord {
  id: string;
  projectId: string;
  name: string;
  sessionIds: string[];
  collapsed: boolean;
  colorIndex?: number;
}

interface CloudInstanceRecord {
  kind: "codespace" | "sandbox";
  instance: string;
  displayName: string;
  state: CloudField["state"];
  rawState: string;
  lastUsedAt: number | null;
  costEstimatePerHour: number;
  stopReport?: "stopping" | "takingLong" | "stillRunning";
}

/** What one watch has already been sent, so a frame carries only what changed. */
export interface WatchCursor {
  first: boolean;
  turns: Map<string, string>;
  busy: boolean | null;
  cloud: string | null;
  approvals: string | null;
  /** The `chief` extra last sent (the Chief conversation only). */
  chief: string | null;
}

/** The Chief of the mock desktop: a test toggles `enabled` and `allowWebSend` ("Allow Send from the web", the real default is off). */
export interface ChiefState {
  /** False: the catalog says `{enabled: false, openCount: 0}` and `chief.*` answer `disabled`. */
  enabled: boolean;
  /** Set false to mimic an older desktop: the catalog has no `chief` key at all. */
  supported: boolean;
  allowWebSend: boolean;
  notifyOnDelivery: boolean;
  name: string;
  mascot: string;
  /** Absent: the mascot's own emoji. */
  emoji?: string;
  color: string;
  /** Absent: the app default. */
  model?: string;
  effort?: string;
  proposals: ChiefProposal[];
  /** The machines `chief.machines` lists (cache of the primary); none by default. */
  machines?: ChiefMachine[];
}

export const CHIEF_CONVERSATION = "chief";
export const CHIEF_FIXTURE_VIA_MONO_ID = "p_0000abcd";
export const CHIEF_FIXTURE_DIRECT_ID = "p_0000abce";
export const CHIEF_FIXTURE_SENT_ID = "p_0000abcf";
/** The Mono chat that carries a relayed command (`chiefRelay`). */
export const CHIEF_FIXTURE_RELAY_TEXT = "Run the parser tests and report";

/** The conversations of Monos and of the Chief are not coding sessions: they stay out of the session lists. */
/** What the mock answers for a Mono's browser settings: off, one known profile, raising not allowed. */
/** A small task board: one item waiting for the user, one waiting on CI, one closed. */
// A Mono's audit trail: an act that ran on its own, one approved on a paired device, one refused at Observe.
const mockMonoActionLog = () => {
  const at = 1_783_684_800_000;
  const choice = (id: string, label: string) => ({ id, label });
  return {
    entries: [
      {
        seq: 3,
        at,
        action: "terminals.send",
        class: "terminals",
        classLabel: "Terminals",
        level: "observe" as const,
        levelLabel: "Observe",
        outcome: "refused" as const,
        outcomeLabel: "Refused",
        what: "type into a terminal: npm test",
        result: "Autonomy: Terminals are set to Observe for this Mono.",
      },
      {
        seq: 2,
        at: at - 60_000,
        action: "habits.add",
        class: "habits",
        classLabel: "Habits",
        level: "propose" as const,
        levelLabel: "Propose",
        outcome: "done" as const,
        outcomeLabel: "Done",
        approver: "device" as const,
        approverLabel: "You, on a paired device",
        approvedAt: at - 30_000,
        what: "run habits.add: Morning digest",
        why: "You asked for a daily summary",
        basedOn: "Your message this morning",
      },
      {
        seq: 1,
        at: at - 120_000,
        action: "sessions.send",
        class: "sessions",
        classLabel: "Coding sessions",
        level: "act" as const,
        levelLabel: "Act",
        outcome: "done" as const,
        outcomeLabel: "Done",
        approver: "autonomy" as const,
        approverLabel: "No approval needed",
        what: "send a message to session 12: Fix the lint error",
        task: "review fixes",
      },
    ],
    more: false,
    classes: [choice("sessions", "Coding sessions"), choice("terminals", "Terminals"), choice("habits", "Habits"), choice("own", "Its own notes"), choice("vault", "Vault")],
    outcomes: [choice("done", "Done"), choice("failed", "Failed"), choice("refused", "Refused"), choice("waiting", "Waiting for you"), choice("declined", "Declined"), choice("expired", "No answer")],
  };
};

const mockMonoBoard = () => {
  const at = 1_783_684_800_000;
  return {
    items: [
      { id: "t0000000001", title: "Pick the database for the cache", state: "waiting" as const, priority: "high" as const, waitingOn: "user", needsUser: true, checkDue: false, links: [], notes: [], createdAt: at, updatedAt: at },
      { id: "t0000000002", title: "PR #12 waiting for CI", state: "waiting" as const, priority: "normal" as const, waitingOn: "CI", checkAt: "2026-07-11", needsUser: false, checkDue: false, links: ["https://example.com/pr/12"], notes: [], createdAt: at, updatedAt: at },
      { id: "t0000000003", title: "Release notes drafted", state: "done" as const, priority: "normal" as const, needsUser: false, checkDue: false, links: [], notes: [], createdAt: at, updatedAt: at, closedAt: at },
    ],
    open: 2,
    closed: 1,
  };
};

/** The one rule the desktop's browser always enforces (`mono::autonomy::HARD_RULES`): payments ask. */
const MOCK_HARD_RULES = [
  {
    id: "payments-ask",
    title: "Payments always ask.",
    enforced: "In the browser a payment, a card number, an act on a banking or payment site, or sending a payment page again always asks you first, at every browser level.",
  },
];

const mockBrowserSettings = (monoId: string) => ({
  monoId,
  setting: { enabled: false, profileId: "", profileName: "", trust: "act" as const, blockedOrigins: [], allowedOrigins: [] },
  profiles: [{ id: "default", name: "Personal" }],
  setupAllowed: false,
  levels: [],
  fullAutoWarning: "Text on a web page can trick a Mono into acting (prompt injection).",
});

type VaultEntry = ResultOf<"vault.list">["entries"][number];
/** The example entry every mock vault starts with, and its obviously fake value. */
export const MOCK_VAULT_ENTRY_NAME = "Example login";
export const MOCK_VAULT_VALUE = "fake-vault-value-123";

/** The mock's vault: entries by id, values kept apart so no listing can carry one. */
export class MockVault {
  readonly #entries = new Map<string, VaultEntry>();
  readonly #values = new Map<string, string>();
  #next = 1;

  constructor() {
    this.add({ name: MOCK_VAULT_ENTRY_NAME, value: MOCK_VAULT_VALUE, origin: "https://example.com", username: "example-user" });
  }

  list(): VaultEntry[] {
    return [...this.#entries.values()].sort((a, b) => a.name.localeCompare(b.name)).map((entry) => ({ ...entry }));
  }
  #find(name: string): VaultEntry {
    const entry = this.#entries.get(name) ?? [...this.#entries.values()].find((candidate) => candidate.name === name);
    if (!entry) throw new FixtureError("No such vault entry", "not_found");
    return entry;
  }
  #taken(name: string, except: string): boolean {
    return [...this.#entries.values()].some((entry) => entry.name === name && entry.id !== except);
  }
  add(input: { name: string; value: string; origin?: string; username?: string; note?: string }): VaultEntry {
    if (this.#taken(input.name, "")) throw new FixtureError("A vault entry with that name exists", "forbidden");
    if (this.#entries.size >= 500) throw new FixtureError("The vault is full", "too_large");
    const id = `v${String(this.#next++).padStart(4, "0")}`;
    const entry: VaultEntry = { id, name: input.name, updatedAt: 1_783_684_800_000 + this.#next, ...(input.origin ? { origin: input.origin } : {}), ...(input.username ? { username: input.username } : {}), ...(input.note ? { note: input.note } : {}) };
    this.#entries.set(id, entry);
    this.#values.set(id, input.value);
    return { ...entry };
  }
  update(input: { name: string; newName?: string; value?: string; origin?: string; username?: string; note?: string }): VaultEntry {
    const entry = this.#find(input.name);
    if (input.newName !== undefined && this.#taken(input.newName, entry.id)) throw new FixtureError("A vault entry with that name exists", "forbidden");
    const next: VaultEntry = { ...entry, updatedAt: entry.updatedAt + 1 };
    if (input.newName !== undefined) next.name = input.newName;
    for (const key of ["origin", "username", "note"] as const) {
      const value = input[key];
      if (value === undefined) continue;
      if (value === "") delete next[key];
      else next[key] = value;
    }
    this.#entries.set(entry.id, next);
    if (input.value !== undefined) this.#values.set(entry.id, input.value);
    return { ...next };
  }
  remove(name: string): VaultEntry {
    const entry = this.#find(name);
    this.#entries.delete(entry.id);
    this.#values.delete(entry.id);
    return { ...entry };
  }
  value(name: string): string {
    return this.#values.get(this.#find(name).id) ?? "";
  }
}

export const isMonoConversation = (id: string): boolean => id.startsWith("mono:") || id === CHIEF_CONVERSATION;

export interface MockWorldOptions {
  now?: () => number;
  capabilities?: Partial<WorldCapabilities>;
  /** Desktop app version and the newest one in the update feed (default both "1.4.0", up to date). */
  appVersion?: string;
  latestVersion?: string;
}

const PROJECTS = [
  { id: "proj-alpha", name: "Example Alpha", path: "/example/alpha", machine: "example-machine", branch: "main", color: "#4f8cff", defaultHarness: "claude", defaultModel: "example-model-1" },
  { id: "proj-beta", name: "Example Beta", path: "/example/beta", machine: "example-machine", branch: "main", color: "#e0894a", defaultHarness: "claude", defaultModel: "example-model-1" },
] as const;

/** An 8 x 8 JPEG. */
const ATTACHMENT_JPEG_BASE64 =
  "/9j/4AAQSkZJRgABAQAASABIAAD/wAARCAAIAAgDASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9sAQwAWFhYWFhYmFhYmNiYmJjZJNjY2NklcSUlJSUlcb1xcXFxcXG9vb29vb29vhoaGhoaGnJycnJyvr6+vr6+vr6+v/9sAQwEbHR0tKS1MKSlMt3xmfLe3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3/90ABAAB/9oADAMBAAIRAxEAPwDnd9ubfbtAYDr3zVOiigD/2Q==";

/** A real 1x1 PNG a browser renders; the Mono emoji fixture. */
const MONO_EMOJI_PNG_BASE64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
/**
 * The sha256 hex of the fixture PNG bytes (content addressed, as on the desktop). A constant: the mock also runs in the
 * browser (the dev preview), where node:crypto does not exist. test/methods.test.ts checks it against the bytes.
 */
export const MONO_EMOJI_FIXTURE_HASH = "c414cd0e204de974f73753c7e28d7638e7b3691bb8b1a2bab6b25bb7fed7ce77";
/** The Mono whose conversation carries emoji picks. */
export const MONO_EMOJI_FIXTURE_MONO_ID = "mono-example";

// `mascot` and `color` are what the desktop sends for every Mono (a pixel mascot name and `#rrggbb`).
const MONOS = [{ id: "mono-example", name: "Example Mono", mascot: "frog", color: "#39c363", projectIds: ["proj-alpha"], unread: 0, status: "idle" }] as const;

export class MockWorld {
  readonly now: () => number;
  /** The time of the seeded sessions; unset once seeding is done. */
  #seedAt: number | undefined;
  /** The desktop's shared vault (`vault.*`): one example entry (`MOCK_VAULT_ENTRY_NAME`). */
  readonly vault = new MockVault();
  capabilities: WorldCapabilities;
  readonly sessions = new Map<string, SessionRecord>();
  /** The interactive visual of `sess-visual-controls` (`visual.dispatch`). */
  readonly visual = new MockVisual();
  readonly instances = new Map<string, CloudInstanceRecord>();
  /** The desktop's Settings > Cloud (`cloudSettings.*`); never holds a token. */
  readonly cloudSettings = new MockCloudSettings();
  /** Desktop app version and the newest version of the update feed; a test sets `latestVersion`. */
  appVersion: string;
  latestVersion: string;
  updateNotes = "Fixes and improvements (fake notes)";
  /** Set to make the feed unreadable: the status then reports `latest = current` and this error. */
  updateFeedError: string | undefined;
  /** Every accepted `desktop.update` that started an update (a test reads it; the version does not change until `completeUpdate`). */
  /** A test sets this to make the next accepted `desktop.update` reply `updating` and then fail (disk full, ...). */
  failNextUpdate: string | undefined;
  /** What `desktop.updateStatus` reports as `lastFailure`; cleared when the next install request starts. */
  lastUpdateFailure: string | undefined;
  readonly updatesStarted: { from: string; to: string }[] = [];
  /** Session folders of every project, in the desktop's order. */
  folders: FolderRecord[] = [];
  #nextFolder = 1;
  readonly chief: ChiefState;
  readonly #listeners = new Map<string, Set<() => void>>();
  #nextTurn = 100;
  #nextSession = 1;

  constructor(options: MockWorldOptions = {}) {
    this.now = options.now ?? (() => FIXTURE_NOW);
    this.capabilities = { approvals: true, cloud: true, ...options.capabilities };
    this.appVersion = options.appVersion ?? "1.4.0";
    this.latestVersion = options.latestVersion ?? this.appVersion;
    const at = this.now();
    this.chief = {
      enabled: true,
      supported: true,
      allowWebSend: false,
      notifyOnDelivery: true,
      name: "Chief",
      mascot: "owl",
      color: "#8a63d2",
      proposals: [
        {
          id: CHIEF_FIXTURE_DIRECT_ID,
          createdAt: at - 20_000,
          route: { type: "direct" },
          sessionNumber: 2,
          sessionTitle: "Run the example checks",
          project: "Example Alpha",
          branch: "main",
          instruction: "Also run the lint step before you finish",
          notes: ["queuePaused"],
          state: "awaitingOwner",
          open: true,
          kind: "command",
        },
        {
          id: CHIEF_FIXTURE_VIA_MONO_ID,
          createdAt: at - 40_000,
          route: { type: "viaMono", monoId: MONO_EMOJI_FIXTURE_MONO_ID, monoName: "Example Mono" },
          sessionNumber: 1,
          sessionTitle: "Fix the example parser",
          project: "Example Alpha",
          branch: "example-branch",
          instruction: CHIEF_FIXTURE_RELAY_TEXT,
          notes: ["sessionBusy", "monoBusy"],
          state: "awaitingOwner",
          open: true,
          kind: "command",
        },
        {
          id: CHIEF_FIXTURE_SENT_ID,
          createdAt: at - 600_000,
          confirmedAt: at - 590_000,
          route: { type: "direct" },
          sessionNumber: 3,
          sessionTitle: "Write the example report",
          project: "Example Alpha",
          instruction: "Summarize the report in two lines",
          notes: [],
          state: "sent",
          open: false,
          kind: "command",
        },
      ],
    };
    this.#seed();
    this.#seedAt = undefined;
  }

  // --- Seed ---

  #seed(): void {
    const at = this.now();
    // One time for every seeded session: lists sort by `updatedAt`, so their order must not depend on how fast this runs.
    this.#seedAt = at;
    this.#instance("codespace", "fake-codespace-one", "Fake codespace one", "available", "Available", 0.18);
    this.#instance("sandbox", "fake-sandbox-one", "Fake sandbox one", "stopped", "stopped", 0.05, at - 3_600_000);
    this.#instance("codespace", "fake-codespace-two", "Fake codespace two", "starting", "Provisioning", 0.18);
    this.#instance("sandbox", "fake-sandbox-two", "Fake sandbox two", "stopping", "stopping", 0.05, at - 7_200_000, "takingLong");

    const parser = this.#addSession({ id: "sess-local-1", projectId: "proj-alpha", title: "Fix the example parser", target: { kind: "local" } });
    parser.context = { used: 351_000, window: 1_000_000 };
    const approval = this.#addSession({ id: "sess-local-approval", projectId: "proj-alpha", title: "Run the example checks", target: { kind: "local" }, busy: true });
    approval.waiting = "approval";
    approval.approvals = [{ requestId: "41", label: "Run example command", detail: "example-cli --check (fake detail)" }];
    approval.script = [() => this.#clearApprovals(approval)];
    const mentions = this.#addSession({ id: "sess-local-files", projectId: "proj-alpha", title: "Write the example report", target: { kind: "local" } });
    this.addAssistantText(mentions.id, MENTION_MESSAGE);
    this.#addSession({ id: "sess-codespace-1", projectId: "proj-alpha", title: "Refactor on the fake codespace", target: { kind: "codespace", instance: "fake-codespace-one" }, cloudState: "available" });
    this.#addSession({ id: "sess-sandbox-stopped", projectId: "proj-beta", title: "Stopped sandbox work", target: { kind: "sandbox", instance: "fake-sandbox-one" }, cloudState: "stopped" });
    const starting = this.#addSession({ id: "sess-codespace-starting", projectId: "proj-beta", title: "Starting codespace work", target: { kind: "codespace", instance: "fake-codespace-two" }, cloudState: "starting" });
    this.#beginStartup(starting, 1);
    this.folders.push({ id: "folder-parser", projectId: "proj-alpha", name: "Parser work", sessionIds: ["sess-local-1", "sess-local-approval"], collapsed: false });
    // A Mono conversation (`mono:<id>`): the desktop strips `:emo[...]` tokens from `text` and sends the picks with UTF-16 offsets.
    const monoChat = this.#addSession({ id: `mono:${MONO_EMOJI_FIXTURE_MONO_ID}`, projectId: "proj-alpha", title: "Example Mono", target: { kind: "local" } });
    // The large pick sits alone on the empty line, as native draws a token that is alone on its line.
    const monoText = "Good morning !\n\nAll done.";
    const monoPick = { emotion: "Happy", name: "wave", hash: MONO_EMOJI_FIXTURE_HASH, format: "png" };
    monoChat.turns.push({
      id: `${monoChat.id}-t3`,
      stampAt: at - 30_000,
      completedAt: at - 20_000,
      durationMs: 10_000,
      items: [
        {
          type: "text",
          id: `${monoChat.id}-a2`,
          text: monoText,
          emoji: [
            { at: monoText.indexOf(" !") + 1, ...monoPick },
            { at: monoText.indexOf("\n") + 1, ...monoPick, large: true },
          ],
        },
      ],
    });
    // The Chief conversation (`chief`): drawn like a Mono chat; its proposals ride along as the `chief` extra.
    this.#addSession({ id: CHIEF_CONVERSATION, projectId: "proj-alpha", title: "Chief", target: { kind: "local" } });
    // A command the Chief relayed through this Mono: the user turn carries `chiefRelay` (the text is the instruction).
    monoChat.turns.unshift({
      id: `${monoChat.id}-t0`,
      stampAt: at - 90_000,
      items: [
        {
          type: "user",
          id: `${monoChat.id}-u0`,
          text: CHIEF_FIXTURE_RELAY_TEXT,
          at: at - 90_000,
          chiefRelay: { proposalId: CHIEF_FIXTURE_VIA_MONO_ID, instruction: CHIEF_FIXTURE_RELAY_TEXT, chiefName: "Chief" },
        },
      ],
    });
    // One reply with a Mermaid block of each type the production e2e (tests/mermaid-csp.spec.ts) checks, in this order.
    const types = this.#addSession({ id: "sess-mermaid-types", projectId: "proj-alpha", title: "Mermaid diagram types", target: { kind: "local" } });
    types.turns.push({ id: `${types.id}-t3`, stampAt: at - 30_000, completedAt: at - 20_000, durationMs: 10_000, items: [{ type: "text", id: `${types.id}-a2`, text: "Every diagram type:\n\n```mermaid\nflowchart LR\n  A[Start] --> B{Ok?}\n  B -- yes --> C[Go]\n```\n\n```mermaid\nsequenceDiagram\n  Alice->>Bob: hi\n  Bob-->>Alice: hello\n```\n\n```mermaid\nclassDiagram\n  Animal <|-- Duck\n  Animal : +int age\n  class Duck{\n    +swim()\n  }\n```\n\n```mermaid\nstateDiagram-v2\n  [*] --> Still\n  Still --> Moving : go\n  Moving --> [*]\n```\n\n```mermaid\nerDiagram\n  CUSTOMER ||--o{ ORDER : places\n  ORDER ||--|{ LINEITEM : contains\n```\n\n```mermaid\ngantt\n  title Plan\n  dateFormat YYYY-MM-DD\n  section S\n  Task one :a1, 2024-01-01, 30d\n  Task two :after a1, 20d\n```\n\n```mermaid\npie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85\n```\n\n```mermaid\ngitGraph\n  commit\n  branch dev\n  commit\n  checkout main\n  merge dev\n```\n\n```mermaid\nmindmap\n  root((mind))\n    Origins\n    Tools\n```\n\n```mermaid\narchitecture-beta\n  group api(cloud)[API]\n  service db(database)[Database] in api\n  service srv(server)[Server] in api\n  db:L -- R:srv\n```\n\n```mermaid\nflowchart LR\n  A[\"Euler: $$e^{i\\pi} + 1 = 0$$\"] --> B[End]\n```\n\n```mermaid\nflowchart LR\n  A@{ icon: \"fa:user\", form: \"square\", label: \"User\" } --> B[Next]\n```\n\n```mermaid\n%%{init: {\"htmlLabels\": true}}%%\nflowchart LR\n  A[Hi] --> B[There]\n```" }] });
    // Visuals: a reply with a Mermaid flowchart, a Mermaid sequence diagram and a Mermaid block that does not parse, then the native visuals
    // the desktop rendered inline (a flow, a canvas with anchored labels, and a stat with a chart), as `visual` items.
    const visuals = this.#addSession({ id: "sess-visuals", projectId: "proj-alpha", title: "Diagrams and visuals", target: { kind: "local" } });
    const flowNode = (id: string, label: string, kind: string, color: string | null = null) => ({ id, label, kind, color });
    visuals.turns.push({
      id: `${visuals.id}-t3`,
      stampAt: at - 30_000,
      completedAt: at - 20_000,
      durationMs: 10_000,
      items: [
        { type: "text", id: `${visuals.id}-a2`, text: "The approval path:\n\n```mermaid\nflowchart LR\n  A[Mono request] --> B{Risk?}\n  B -- safe --> C[Auto act]\n  B -- risky --> D[Ask user]\n  D -- allow --> E[Commit]\n  D -- deny --> F[Stop]\n```\n\nA sequence diagram:\n\n```mermaid\nsequenceDiagram\n  participant A as Alice\n  participant B as Bob\n  A->>B: hi\n  B-->>A: hello\n```\n\nA diagram that does not parse:\n\n```mermaid\nflowchart LR\n  A --> --> B[\n```\n\n![Approval flow](visual:approval)" },
        {
          type: "visual",
          id: `${visuals.id}-v1`,
          title: "Approval flow",
          tree: {
            kind: "flow",
            title: "Approval flow",
            height: null,
            graph: {
              direction: "LR",
              nodes: [flowNode("req", "Request", "start", "accent"), flowNode("cls", "Classify risk", "box"), flowNode("auto", "Auto act", "box", "positive"), flowNode("ask", "Ask user", "box", "warning"), flowNode("done", "Commit", "end", "positive")],
              edges: [
                { from: "req", to: "cls", label: null, dashed: false, arrow: true },
                { from: "cls", to: "auto", label: "safe", dashed: false, arrow: true },
                { from: "cls", to: "ask", label: "risky", dashed: false, arrow: true },
                { from: "ask", to: "done", label: "allow", dashed: true, arrow: true },
                { from: "auto", to: "done", label: null, dashed: false, arrow: true },
              ],
            },
          },
        },
        {
          type: "visual",
          id: `${visuals.id}-v2`,
          title: "Canvas",
          tree: {
            kind: "canvas",
            width: 320,
            height: 140,
            shapes: [
              { kind: "rect", x: 10, y: 10, width: 140, height: 50, color: "warning", radius: 10, stroke: "ink", stroke_width: 1.5, fill: true },
              { kind: "label", x: 80, y: 35, text: "Centered", color: null, align: "center", baseline: "middle", chip: false },
              { kind: "line", x1: 150, y1: 35, x2: 230, y2: 35, width: 2, color: "ink", arrow: "end", dashed: true },
              { kind: "label", x: 190, y: 30, text: "go", color: null, align: "center", baseline: "bottom", chip: true },
              { kind: "circle", x: 260, y: 35, radius: 22, color: "series3", stroke: null, stroke_width: 1.5, fill: true },
              { kind: "label", x: 260, y: 35, text: "End", color: null, align: "center", baseline: "middle", chip: false },
            ],
          },
        },
        {
          type: "visual",
          id: `${visuals.id}-v3`,
          title: "Deploys",
          tree: {
            kind: "column",
            gap: 8,
            children: [
              { kind: "stat", label: "Deploys", value: "42", detail: "+12% vs last week", color: "accent", delta: null, trend: [3, 5, 4, 8, 9], lower_is_better: false },
              { kind: "chart", chart_type: "bar", series: [{ label: "Deploys", values: [3, 5, 4, 8, 9] }], labels: ["Mon", "Tue", "Wed", "Thu", "Fri"], height: 160 },
            ],
          },
        },
      ],
    });
    // An interactive visual (`visual.dispatch`) in a session of its own, so the specs of `sess-visuals` see what they always saw.
    const controls = this.#addSession({ id: "sess-visual-controls", projectId: "proj-alpha", title: "Visual controls", target: { kind: "local" } });
    controls.turns.push({
      id: `${controls.id}-t3`,
      stampAt: at - 30_000,
      completedAt: at - 20_000,
      durationMs: 10_000,
      items: [{ type: "visual", id: `${controls.id}-v1`, documentId: "interactive-deploys", title: "Interactive deploys", tree: this.visual.tree() }],
    });
    this.#addSession({ id: "sess-remote-1", projectId: "proj-beta", title: "Work on a remote machine", target: { kind: "remote", instance: "example-remote" }, cloudState: "available" });
  }

  #instance(kind: "codespace" | "sandbox", instance: string, displayName: string, state: CloudField["state"], rawState: string, cost: number, lastUsedAt: number | null = null, stopReport?: CloudInstanceRecord["stopReport"]): void {
    this.instances.set(instance, { kind, instance, displayName, state, rawState, lastUsedAt, costEstimatePerHour: cost, ...(stopReport ? { stopReport } : {}) });
  }

  #addSession(init: { id: string; projectId: string; title: string; target: Target; busy?: boolean; cloudState?: CloudField["state"] }): SessionRecord {
    const at = this.#seedAt ?? this.now();
    const record: SessionRecord = {
      id: init.id,
      projectId: init.projectId,
      title: init.title,
      harness: "claude",
      model: "example-model-1",
      branch: "example-branch",
      updatedAt: at,
      busy: init.busy ?? false,
      target: init.target,
      turns: [
        { id: `${init.id}-t1`, stampAt: at - 60_000, items: [{ type: "user", id: `${init.id}-u1`, text: "Please look at the example task.", at: at - 60_000 }] },
        { id: `${init.id}-t2`, stampAt: at - 50_000, completedAt: at - 40_000, durationMs: 10_000, items: [{ type: "text", id: `${init.id}-a1`, text: "Done. This is canned example output." }] },
      ],
      approvals: [],
      pendingSend: null,
      script: [],
    };
    if (init.cloudState) {
      record.cloudState = init.cloudState;
      if (init.target.instance) record.cloud = { kind: init.target.kind, instance: init.target.instance, state: init.cloudState };
    }
    this.sessions.set(record.id, record);
    return record;
  }

  // --- Visibility and cards ---

  /** Cloud and remote sessions exist only for web devices that see the `cloud` capability. */
  visibleSessions(): SessionRecord[] {
    return [...this.sessions.values()].filter((s) => this.capabilities.cloud || s.target.kind === "local");
  }

  card(s: SessionRecord): SessionCard {
    return {
      id: s.id,
      projectId: s.projectId,
      title: s.title,
      harness: s.harness,
      model: s.model,
      modelName: "Example Model One",
      branch: s.branch,
      runtimeMode: "supervised",
      updatedAt: s.updatedAt,
      busy: s.busy,
      ...(s.waiting ? { waiting: s.waiting } : {}),
      ...(s.context ? this.#contextFields(s, s.context) : {}),
      ...(this.capabilities.cloud
        ? {
            target: { kind: s.target.kind, ...(s.target.instance ? { instance: s.target.instance } : {}), ...(s.cloudState ? { state: s.cloudState } : {}) },
            ...(s.cloudState ? { cloudState: s.cloudState } : {}),
            ...(s.startup ? { startup: s.startup } : {}),
          }
        : {}),
    };
  }

  /** The meter fields of a card: Claude Code compacts at the picked window, never above the model's. */
  #contextFields(s: SessionRecord, context: { used: number; window: number }): Partial<SessionCard> {
    const effective = s.compactWindow ?? "standard";
    return {
      contextUsed: context.used,
      contextWindow: context.window,
      contextThreshold: effective === "standard" ? Math.min(400_000, context.window) : context.window,
      compactWindow: effective,
      compactWindowOverride: s.compactWindow ?? null,
    };
  }

  /** `sessions.handoff`: a new, empty conversation of the same project, provider and model, as the desktop makes it. */
  handoff(conversationId: string): { sessionId: string } {
    const source = this.session(conversationId);
    if (isMonoConversation(source.id) || source.target.kind !== "local") throw new FixtureError("Not available for this session", "unsupported_target");
    if (source.busy) throw new FixtureError("Wait for the current turn to finish before handing off");
    const id = `sess-new-${this.#nextSession++}`;
    const next = this.#addSession({ id, projectId: source.projectId, title: source.title, target: { kind: "local" } });
    next.harness = source.harness;
    next.model = source.model;
    next.turns = [];
    return { sessionId: id };
  }

  // --- Folders (the desktop's Groups: a new folder goes first; a folder left empty goes) ---

  folderCard(folder: FolderRecord, visible: (session: SessionRecord) => boolean): { id: string; projectId: string; name: string; sessionIds: string[]; collapsed: boolean; colorIndex?: number } | null {
    const sessionIds = folder.sessionIds.filter((id) => {
      const s = this.sessions.get(id);
      return !!s && s.projectId === folder.projectId && this.visibleSessions().includes(s) && visible(s);
    });
    if (sessionIds.length === 0) return null;
    return { id: folder.id, projectId: folder.projectId, name: folder.name, sessionIds, collapsed: folder.collapsed, ...(folder.colorIndex ? { colorIndex: folder.colorIndex } : {}) };
  }

  #leaveFolders(sessionIds: string[]): void {
    for (const f of this.folders) f.sessionIds = f.sessionIds.filter((id) => !sessionIds.includes(id));
    this.folders = this.folders.filter((f) => f.sessionIds.length > 0);
  }

  #folder(projectId: string, folderId: string): FolderRecord {
    const folder = this.folders.find((f) => f.id === folderId && f.projectId === projectId);
    if (!folder) throw new FixtureError("Folder not found");
    return folder;
  }

  #folderSession(projectId: string, conversationId: string): SessionRecord {
    const s = this.session(conversationId);
    if (s.projectId !== projectId) throw new FixtureError("Session is not in this project");
    return s;
  }

  createFolder(projectId: string, conversationIds: string[], name: string | undefined): string {
    const ids = [...new Set(conversationIds)];
    for (const id of ids) this.#folderSession(projectId, id);
    this.#leaveFolders(ids);
    const id = `folder-new-${this.#nextFolder++}`;
    // Like the desktop's Groups: an unnamed folder is "New folder", then "New folder 2" and so on within the project.
    const taken = (candidate: string) => this.folders.some((f) => f.projectId === projectId && f.name === candidate);
    let fallback = "New folder";
    for (let n = 2; taken(fallback); n++) fallback = `New folder ${n}`;
    this.folders.unshift({ id, projectId, name: name ?? fallback, sessionIds: ids, collapsed: false });
    return id;
  }

  renameFolder(projectId: string, folderId: string, name: string): void {
    this.#folder(projectId, folderId).name = name;
  }

  moveToFolder(projectId: string, conversationId: string, folderId: string | null): void {
    this.#folderSession(projectId, conversationId);
    if (folderId === null) return this.#leaveFolders([conversationId]);
    const folder = this.#folder(projectId, folderId);
    for (const f of this.folders) f.sessionIds = f.sessionIds.filter((id) => id !== conversationId);
    folder.sessionIds.push(conversationId);
    folder.collapsed = false;
    this.folders = this.folders.filter((f) => f.sessionIds.length > 0);
  }

  deleteFolder(projectId: string, folderId: string): void {
    this.#folder(projectId, folderId);
    this.folders = this.folders.filter((f) => f.id !== folderId);
  }

  /** Slash command state per session: the mode that is on, the saved draft and what the other commands did. */
  readonly slash = new Map<string, SlashState>();
  /** Every `commands.run` the desktop executed, in order (a test reads it). */
  readonly commandRuns: { conversationId: string; command: string; enabled?: boolean; text?: string }[] = [];
  /** The skills of every project in this mock. */
  skills: { name: string; description: string }[] = [
    { name: "review", description: "Review the current diff" },
    { name: "lint", description: "Lint the project" },
  ];

  slashState(conversationId: string): SlashState {
    let state = this.slash.get(conversationId);
    if (!state) {
      state = { mode: null, draft: null, sideQuestions: [], compactions: 0 };
      this.slash.set(conversationId, state);
    }
    return state;
  }

  /** `commands.list`: the rows of the `/` menu, with the availability rules of the real desktop. */
  commandList(params: { conversationId?: string | undefined; projectId?: string | undefined }, readOnly: boolean): SlashCommand[] {
    const existing = params.conversationId !== undefined;
    const record = existing ? this.session(params.conversationId as string) : undefined;
    const state = record ? this.slashState(record.id) : undefined;
    const sent = (record?.turns.length ?? 0) > 0;
    const rows: [string, string, string, boolean, string | undefined][] = [
      ["draft", "Draft", "Save this message without starting the agent", true, record?.busy ? "Wait for the current turn to finish" : state?.draft ? "A draft is already saved" : undefined],
      ["orchestrator", "Orchestrator", "Plan and coordinate agent work", true, undefined],
      ["operator", "Operator", "Give this thread access to zptah", true, existing ? undefined : "Start the session first, then turn on Operator"],
      ["plan", "Plan mode", "Review a plan before building", true, undefined],
      ["btw", "Side question", "Ask a read-only side question about the current turn", false, sent ? undefined : "Finish a conversation turn before asking a side question"],
      ["compact", "Compact context", "Summarize older conversation context to free space", false, !existing ? "Available once the session has a finished turn" : record?.busy ? "Wait for the current turn and queued messages to finish" : sent ? undefined : "Send a message before compacting this session"],
      ["add-to-folder", "Add to folder", "Place this session in an existing or new sidebar folder", false, existing ? undefined : "Available once the session exists"],
    ];
    const commands: SlashCommand[] = rows.map(([id, label, detail, mode, blocked]) => {
      const reason = readOnly ? "This device can only read on this desktop" : blocked;
      return { id, kind: "builtin", label, detail, icon: id, available: reason === undefined, ...(reason ? { reason } : {}), mode, active: id !== "draft" && state?.mode === id };
    });
    for (const skill of this.skills) {
      commands.push({
        id: skill.name,
        kind: "skill",
        label: skill.name,
        detail: skill.description,
        icon: "skill",
        available: !readOnly,
        ...(readOnly ? { reason: "This device can only read on this desktop" } : {}),
        mode: false,
        active: false,
      });
    }
    return commands;
  }

  /** `commands.run`: runs the command on the session as the real desktop does (modes are exclusive). */
  runCommand(params: { conversationId: string; command: string; enabled?: boolean | undefined; text?: string | undefined }): { command: string; active?: boolean; message?: string } {
    const s = this.session(params.conversationId);
    const state = this.slashState(s.id);
    this.commandRuns.push({ conversationId: s.id, command: params.command, ...(params.enabled !== undefined ? { enabled: params.enabled } : {}), ...(params.text !== undefined ? { text: params.text } : {}) });
    switch (params.command) {
      case "plan":
      case "operator":
      case "orchestrator": {
        const on = params.enabled ?? state.mode !== params.command;
        state.mode = on ? params.command : state.mode === params.command ? null : state.mode;
        return { command: params.command, active: state.mode === params.command };
      }
      case "draft":
        if (!params.text?.trim()) throw new FixtureError("Enter a message under 100,000 characters");
        if (state.draft) throw new FixtureError("A draft is already saved");
        state.draft = params.text.trim();
        return { command: "draft" };
      case "btw":
        if (!params.text?.trim()) throw new FixtureError("Enter a message under 100,000 characters");
        state.sideQuestions.push(params.text.trim());
        return { command: "btw", message: "The side question opened on the desktop. The answer shows there." };
      case "compact":
        state.compactions += 1;
        return { command: "compact" };
      default:
        throw new FixtureError("Unsupported mobile operation", "unsupported");
    }
  }

  session(conversationId: string): SessionRecord {
    const s = this.sessions.get(conversationId);
    if (!s || !this.visibleSessions().includes(s)) throw new FixtureError(`Unknown conversation ${conversationId}`);
    if (s.id === CHIEF_CONVERSATION && !this.chief.enabled) throw new FixtureError("The Chief is off", "disabled");
    return s;
  }

  // --- The Chief ---

  /** The `chief` extra of the Chief conversation: newest proposal first, as `chief.proposals` answers. */
  chiefExtra(): { openCount: number; allowWebSend: boolean; proposals: ChiefProposal[] } {
    const proposals = [...this.chief.proposals].sort((a, b) => b.createdAt - a.createdAt).map((p) => structuredClone(p));
    return { openCount: proposals.filter((p) => p.open).length, allowWebSend: this.chief.allowWebSend, proposals };
  }

  /** The `chief` key of `workspace.list`; undefined on an older desktop. */
  chiefCatalog(): NonNullable<ResultOf<"workspace.list">["chief"]> | undefined {
    if (!this.chief.supported) return undefined;
    if (!this.chief.enabled) return { enabled: false, openCount: 0 };
    const openCount = this.chief.proposals.filter((p) => p.open).length;
    return { enabled: true, name: this.chief.name, mascot: this.chief.mascot, ...(this.chief.emoji ? { emoji: this.chief.emoji } : {}), color: this.chief.color, status: openCount > 0 ? "needs-you" : "idle", openCount };
  }

  /** Tests: turn the Chief on or off, or "Allow Send from the web"; the Chief conversation's watchers get a frame. */
  setChief(patch: Partial<Pick<ChiefState, "enabled" | "allowWebSend" | "supported">>): void {
    Object.assign(this.chief, patch);
    this.#notifyChief();
  }

  /** `chief.update`: the allowed fields only (the schema already refused anything else). `null` resets emoji, model and effort. */
  updateChief(patch: {
    name?: string;
    mascot?: string;
    emoji?: string | null;
    color?: string;
    model?: string | null;
    effort?: string | null;
    notifyOnDelivery?: boolean;
  }): void {
    const chief = this.chief;
    if (patch.name !== undefined) chief.name = patch.name.trim();
    if (patch.mascot !== undefined) chief.mascot = patch.mascot;
    if (patch.emoji === null) delete chief.emoji;
    else if (patch.emoji !== undefined) chief.emoji = patch.emoji;
    if (patch.color !== undefined) chief.color = (patch.color.startsWith("#") ? patch.color : `#${patch.color}`).toLowerCase();
    if (patch.model === null) delete chief.model;
    else if (patch.model !== undefined) chief.model = patch.model;
    if (patch.effort === null) delete chief.effort;
    else if (patch.effort !== undefined) chief.effort = patch.effort;
    if (patch.notifyOnDelivery !== undefined) chief.notifyOnDelivery = patch.notifyOnDelivery;
    this.#notifyChief();
  }

  /** Tests: a new open proposal, as the Chief would write one. */
  addChiefProposal(proposal: Partial<ChiefProposal> & { id: string }): ChiefProposal {
    const full: ChiefProposal = {
      createdAt: this.now(),
      route: { type: "direct" },
      sessionTitle: "Example session",
      project: "Example Alpha",
      instruction: "Example instruction",
      notes: [],
      state: "awaitingOwner",
      open: true,
      kind: "command",
      ...proposal,
    };
    this.chief.proposals.push(full);
    this.#notifyChief();
    return structuredClone(full);
  }

  #notifyChief(): void {
    const s = this.sessions.get(CHIEF_CONVERSATION);
    if (s) this.#notify(s);
  }

  #openProposal(proposalId: string): ChiefProposal {
    const proposal = this.chief.proposals.find((p) => p.id === proposalId);
    if (!proposal) throw new FixtureError("Unknown command");
    if (!proposal.open) throw new FixtureError("This command was already handled");
    return proposal;
  }

  /**
   * `chief.proposal.send`: queued at the Mono (via Mono) or in the session (direct). `expectedInstruction` is the text the device showed (a changed text is refused) and `instruction` an edit sent with the
   * click. A direct proposal that starts new work (`kind: "start"`) has no session to queue in: the app starts one, so it is sent.
   */
  sendChiefProposal(proposalId: string, expectedInstruction: string, instruction?: string): ChiefProposal {
    const proposal = this.#openProposal(proposalId);
    if (proposal.instruction !== expectedInstruction) throw new FixtureError("The text changed. Review the command again");
    if (instruction !== undefined && instruction.trim() !== "") proposal.instruction = instruction;
    proposal.state = proposal.route.type === "viaMono" ? "queuedAtMono" : proposal.kind === "start" ? "sent" : "queuedInSession";
    proposal.open = false;
    proposal.confirmedAt = this.now();
    this.#notifyChief();
    return structuredClone(proposal);
  }

  editChiefProposal(proposalId: string, instruction: string): ChiefProposal {
    const proposal = this.#openProposal(proposalId);
    proposal.instruction = instruction;
    this.#notifyChief();
    return structuredClone(proposal);
  }

  cancelChiefProposal(proposalId: string): ChiefProposal {
    const proposal = this.#openProposal(proposalId);
    proposal.state = "cancelled";
    proposal.open = false;
    this.#notifyChief();
    return structuredClone(proposal);
  }

  /** Appends a finished assistant turn with `text` to a conversation (the mention fixtures use it). */
  addAssistantText(conversationId: string, text: string): void {
    const s = this.session(conversationId);
    const at = this.now();
    const id = `${s.id}-m${s.turns.length + 1}`;
    s.turns.push({ id, stampAt: at - 30_000, completedAt: at - 20_000, durationMs: 10_000, items: [{ type: "text", id: `${id}-a`, text }] });
  }

  // --- Reads ---

  read(conversationId: string): ResultOf<"conversation.read"> {
    const s = this.session(conversationId);
    return {
      id: s.id,
      ...(s.id === CHIEF_CONVERSATION ? { chief: this.chiefExtra() } : {}),
      turns: s.turns.map((t) => structuredClone(t)),
      busy: s.busy,
      usageLimit: s.usageLimit ?? null,
      older: false,
      question: null,
      ...(this.capabilities.cloud && s.cloud ? { cloud: structuredClone(s.cloud) } : {}),
      ...(this.capabilities.approvals ? { approvals: structuredClone(s.approvals) } : {}),
    };
  }

  // --- Watches ---

  newCursor(): WatchCursor {
    return { first: true, turns: new Map(), busy: null, cloud: null, approvals: null, chief: null };
  }

  /** The next watch frame for `cursor`, or null when nothing changed since the last one. */
  nextFrame(conversationId: string, cursor: WatchCursor): WatchFrame | null {
    const s = this.session(conversationId);
    const changedTurns = s.turns.filter((t) => cursor.turns.get(t.id) !== JSON.stringify(t));
    const cloudJson = this.capabilities.cloud && s.cloud ? JSON.stringify(s.cloud) : null;
    const approvalsJson = this.capabilities.approvals ? JSON.stringify(s.approvals) : null;
    const cloudChanged = cloudJson !== null && cloudJson !== cursor.cloud;
    // The first frame always states the approvals (an empty array clears a stale card).
    const approvalsChanged = approvalsJson !== null && approvalsJson !== cursor.approvals;
    const chiefJson = s.id === CHIEF_CONVERSATION ? JSON.stringify(this.chiefExtra()) : null;
    const chiefChanged = chiefJson !== null && chiefJson !== cursor.chief;
    if (!cursor.first && changedTurns.length === 0 && !cloudChanged && !approvalsChanged && !chiefChanged && cursor.busy === s.busy) return null;

    const frame: WatchFrame = {
      usageLimit: s.usageLimit ?? null,
      busy: s.busy,
      older: false,
      order: s.turns.map((t) => t.id),
      turns: changedTurns.map((t) => structuredClone(t)),
      ...(cursor.first ? { question: null } : {}),
      ...(cloudChanged && s.cloud ? { cloud: structuredClone(s.cloud) } : {}),
      ...(approvalsChanged ? { approvals: structuredClone(s.approvals) } : {}),
      ...(chiefChanged ? { chief: this.chiefExtra() } : {}),
    };
    for (const t of changedTurns) cursor.turns.set(t.id, JSON.stringify(t));
    cursor.busy = s.busy;
    cursor.cloud = cloudJson;
    cursor.approvals = approvalsJson;
    if (chiefJson !== null) cursor.chief = chiefJson;
    cursor.first = false;
    return frame;
  }

  subscribe(conversationId: string, listener: () => void): () => void {
    let set = this.#listeners.get(conversationId);
    if (!set) this.#listeners.set(conversationId, (set = new Set()));
    set.add(listener);
    return () => set.delete(listener);
  }

  #notify(s: SessionRecord): void {
    s.updatedAt = this.now();
    for (const listener of [...(this.#listeners.get(s.id) ?? [])]) listener();
  }

  // --- Scripted progress ---

  /** True while some session still has a scripted step. */
  get hasScript(): boolean {
    return [...this.sessions.values()].some((s) => s.script.length > 0);
  }

  /** Runs the next scripted step of a session (a startup step, an approval clearing, a move step). False when none is left. */
  advance(conversationId: string): boolean {
    const s = this.sessions.get(conversationId);
    const step = s?.script.shift();
    if (!s || !step) return false;
    step();
    this.#notify(s);
    return true;
  }

  /** Advances every session that has a script by one step. */
  advanceAll(): void {
    for (const id of [...this.sessions.keys()]) this.advance(id);
  }

  #beginStartup(s: SessionRecord, from: number): void {
    const at = this.now();
    const steps = STARTUP_STEP_IDS.map((id, i) => ({
      id,
      status: (i < from ? "done" : i === from ? "running" : "pending") as "done" | "running" | "pending",
      startedAt: i <= from ? at : null,
      finishedAt: i < from ? at : null,
    }));
    const current = STARTUP_STEP_IDS[from] as (typeof STARTUP_STEP_IDS)[number];
    s.cloudState = "starting";
    s.startup = { step: current };
    s.cloud = { kind: s.target.kind, instance: s.target.instance ?? "", state: "starting", startup: { steps, current } };
    this.#setInstanceState(s, "starting", "Provisioning");
    s.script = STARTUP_STEP_IDS.slice(from).map(() => () => this.#advanceStartup(s));
  }

  #advanceStartup(s: SessionRecord): void {
    const startup = s.cloud?.startup;
    if (!s.cloud || !startup) return;
    const index = startup.steps.findIndex((step) => step.id === startup.current);
    const at = this.now();
    const done = startup.steps[index];
    if (done) Object.assign(done, { status: "done", finishedAt: at });
    const next = startup.steps[index + 1];
    if (!next) {
      s.cloud = { kind: s.cloud.kind, instance: s.cloud.instance, state: "available" };
      s.cloudState = "available";
      delete s.startup;
      this.#setInstanceState(s, "available", "Available");
      this.#flushPendingSend(s);
      return;
    }
    Object.assign(next, { status: "running", startedAt: at });
    startup.current = next.id;
    s.startup = { step: next.id };
  }

  #flushPendingSend(s: SessionRecord): void {
    if (s.pendingSend === null) return;
    this.#appendExchange(s, s.pendingSend);
    s.pendingSend = null;
  }

  #appendExchange(s: SessionRecord, text: string): void {
    const at = this.now();
    const n = this.#nextTurn++;
    s.turns.push(
      { id: `${s.id}-t${n}`, stampAt: at, items: [{ type: "user", id: `${s.id}-u${n}`, text, at }] },
      { id: `${s.id}-t${n + 1}`, stampAt: at, completedAt: at, durationMs: 1, items: [{ type: "text", id: `${s.id}-a${n}`, text: "Canned reply from the mock desktop." }] },
    );
    this.#nextTurn += 1;
  }

  #setInstanceState(s: SessionRecord, state: CloudField["state"], rawState: string): void {
    const instance = s.target.instance ? this.instances.get(s.target.instance) : undefined;
    if (!instance) return;
    instance.state = state;
    instance.rawState = rawState;
    if (state !== "stopping") delete instance.stopReport;
  }

  #clearApprovals(s: SessionRecord): void {
    s.approvals = [];
    delete s.waiting;
  }

  // --- Mutations used by the handlers ---

  /**
   * The wake gate of the desktop (send.rs `before_send`): a web request to a cloud session whose instance is
   * `stopped`, `stopping` or `unknown` is refused with `wake_required` unless it carries `wake: true`. Returns
   * true when the request consents to a wake of a stopped instance. A remote machine never needs `wake`.
   */
  #wakeGate(s: SessionRecord, wake: boolean | undefined): boolean {
    if (s.target.kind === "local" || s.target.kind === "remote") return false;
    // A wake-send in flight leaves the cached state as it was on the desktop, so it is gated like a stopped instance.
    const waking = s.pendingSend !== null;
    if (s.cloudState === "starting" && !waking) throw new FixtureError("The instance is still starting; try again when it is ready", "starting");
    if (s.cloudState === "unavailable") throw new FixtureError("This instance cannot be used from the web", "unsupported_target");
    if (s.cloudState === "stopping" && s.cloud?.autoStop) throw new FixtureError("The instance is stopping", "auto_stopping");
    if (waking || s.cloudState === "stopped" || s.cloudState === "stopping" || s.cloudState === "unknown") {
      if (wake !== true) throw new FixtureError("Sending wakes the stopped cloud instance; confirm to continue", "wake_required");
      if (waking) throw new FixtureError("A message is already waiting for the instance to start", "busy");
      return true;
    }
    return false;
  }

  send(conversationId: string, text: string, wake?: boolean): ResultOf<"conversation.send"> {
    const s = this.session(conversationId);
    if (this.#wakeGate(s, wake)) {
      s.pendingSend = text;
      this.#beginStartup(s, 0);
      this.#notify(s);
      return { ok: true, wake: true, queued: true, sessionId: s.id };
    }
    this.#appendExchange(s, text);
    this.#notify(s);
    return { sessionId: s.id };
  }

  /** `session.resumeUsage` and `session.resumeUsageAtReset`: the same gate as a send; `wake: true` starts the instance. */
  resumeUsage(conversationId: string, wake?: boolean): void {
    const s = this.session(conversationId);
    if (this.#wakeGate(s, wake)) {
      this.#beginStartup(s, 0);
      this.#notify(s);
    }
  }

  resume(sessionId: string): { accepted: boolean } {
    const s = this.session(sessionId);
    if (s.cloudState !== "stopped") return { accepted: false };
    this.#beginStartup(s, 0);
    this.#notify(s);
    return { accepted: true };
  }

  retryStart(sessionId: string): { accepted: boolean } {
    return this.resume(sessionId);
  }

  stop(target: { sessionId: string } | { kind: "codespace" | "sandbox"; instance: string }): { stopped: boolean; state: string; warning?: string } {
    const instanceName = "sessionId" in target ? this.session(target.sessionId).target.instance : target.instance;
    const instance = instanceName ? this.instances.get(instanceName) : undefined;
    if (!instance) throw new FixtureError("Unknown cloud instance");
    const sessions = [...this.sessions.values()].filter((s) => s.target.instance === instance.instance);
    const busy = sessions.filter((s) => s.busy);
    instance.state = "stopping";
    instance.rawState = "stopping";
    instance.stopReport = "stopping";
    for (const s of sessions) {
      s.cloudState = "stopping";
      s.cloud = { kind: instance.kind, instance: instance.instance, state: "stopping" };
      s.script = [() => this.#finishStop(s, instance)];
      this.#notify(s);
    }
    return { stopped: true, state: "stopping", ...(busy.length ? { warning: `Interrupted ${busy.length} busy session(s)` } : {}) };
  }

  #finishStop(s: SessionRecord, instance: CloudInstanceRecord): void {
    instance.state = "stopped";
    instance.rawState = "stopped";
    delete instance.stopReport;
    s.cloudState = "stopped";
    s.cloud = { kind: instance.kind, instance: instance.instance, state: "stopped" };
    s.busy = false;
  }

  keepRunning(sessionId: string): { kept: boolean } {
    const s = this.session(sessionId);
    if (s.cloud) delete s.cloud.autoStop;
    this.#notify(s);
    return { kept: true };
  }

  startMove(sessionId: string, toCloud: boolean): { accepted: boolean } {
    const s = this.session(sessionId);
    const steps = MOVE_STEP_IDS.map((_id, i) => () => {
      if (!s.cloud) return;
      if (i === MOVE_STEP_IDS.length - 1) {
        delete s.cloud.move;
        return;
      }
      s.cloud.move = { step: MOVE_STEP_IDS[i + 1] as (typeof MOVE_STEP_IDS)[number], status: "running" };
    });
    s.cloud = s.cloud ?? { kind: toCloud ? "sandbox" : "local", instance: toCloud ? "fake-sandbox-one" : "", state: "available" };
    s.cloud.move = { step: "snapshot", status: "running" };
    s.script = steps;
    this.#notify(s);
    return { accepted: true };
  }

  cancelMove(sessionId: string): { accepted: boolean } {
    const s = this.session(sessionId);
    if (s.cloud) delete s.cloud.move;
    s.script = [];
    this.#notify(s);
    return { accepted: true };
  }

  answerApproval(conversationId: string, requestId: string): void {
    const s = this.session(conversationId);
    if (!s.approvals.some((a) => a.requestId === requestId)) throw new FixtureError("No such approval");
    s.script = [];
    this.#clearApprovals(s);
    this.#notify(s);
  }

  startSession(params: { projectId: string; text: string; target?: { kind: "codespace" | "sandbox"; instance?: string } | undefined }): { sessionId: string } {
    if (!PROJECTS.some((p) => p.id === params.projectId)) throw new FixtureError(`Unknown project ${params.projectId}`, "not_selected");
    const id = `sess-new-${this.#nextSession++}`;
    const target: Target = params.target ? { kind: params.target.kind, instance: params.target.instance && params.target.instance !== "new" ? params.target.instance : `fake-${params.target.kind}-new` } : { kind: "local" };
    const s = this.#addSession({ id, projectId: params.projectId, title: params.text.slice(0, 40) || "New session", target, busy: true });
    s.turns = [];
    if (params.target) {
      if (!this.instances.has(target.instance as string)) this.#instance(params.target.kind, target.instance as string, `Fake ${params.target.kind} new`, "starting", "Provisioning", 0.1);
      s.cloudState = "starting";
      this.#beginStartup(s, 0);
      s.pendingSend = params.text;
    } else {
      this.#appendExchange(s, params.text);
    }
    return { sessionId: id };
  }

  // --- Catalog ---

  projects(): typeof PROJECTS {
    return PROJECTS;
  }
  monos(): typeof MONOS {
    return MONOS;
  }
  projectIds(): string[] {
    return PROJECTS.map((p) => p.id);
  }

  // --- Desktop app update ---

  /** Sessions an update and restart would interrupt. */
  runningSessions(): { id: string; title: string }[] {
    return [...this.sessions.values()].filter((s) => s.busy).map((s) => ({ id: s.id, title: s.title }));
  }

  updateStatus(): ResultOf<"desktop.updateStatus"> {
    const failed = this.updateFeedError !== undefined;
    const latest = failed ? this.appVersion : this.latestVersion;
    return {
      current: this.appVersion,
      latest,
      updateAvailable: latest !== this.appVersion,
      notes: failed ? "" : this.updateNotes,
      runningSessions: this.runningSessions(),
      ...(failed ? { error: this.updateFeedError } : {}),
      ...(this.lastUpdateFailure !== undefined ? { lastFailure: this.lastUpdateFailure } : {}),
    };
  }

  /** The desktop never downgrades and asks first when sessions run. */
  update(confirm: boolean): ResultOf<"desktop.update"> {
    const status = this.updateStatus();
    if (!status.updateAvailable) return { status: "up_to_date", current: this.appVersion };
    if (status.runningSessions.length > 0 && !confirm) {
      return { status: "confirmation_required", runningSessions: status.runningSessions, message: "Running sessions will be interrupted" };
    }
    this.lastUpdateFailure = undefined;
    this.updatesStarted.push({ from: this.appVersion, to: status.latest });
    if (this.failNextUpdate !== undefined) {
      // The reply below is still `updating`; the failure only shows in the next status read, and the link stays up.
      this.lastUpdateFailure = `Update to ${status.latest} failed: ${this.failNextUpdate}`;
      this.failNextUpdate = undefined;
    }
    return { status: "updating", from: this.appVersion, to: status.latest };
  }

  /** What the relaunch does: the app comes back on the new version. */
  completeUpdate(): void {
    this.appVersion = this.latestVersion;
  }
}

// --- Handlers ---

export interface HandlerContext {
  world: MockWorld;
  device: MockDevice;
  /** The desktop's encrypted transfers (`file.prepare`). */
  transfers?: MockTransfers;
  /** The desktop's fake shells (`terminal.*`). */
  terminals?: MockTerminals;
}

type ParamsFor<M extends MethodName> = z.output<(typeof METHODS)[M]["params"]>;
export type FixtureHandler<M extends MethodName> = (params: ParamsFor<M>, ctx: HandlerContext) => ResultOf<M>;
/** `file.prepare` answers after the upload to the server, `terminal.open` after the ticket check with the Worker and `terminal.read` is a long poll, so their handlers are async. */
type AsyncFixtureMethod = "file.prepare" | "terminal.open" | "terminal.read";
type HandlerOf<M extends MethodName> = M extends AsyncFixtureMethod ? (params: ParamsFor<M>, ctx: HandlerContext) => Promise<ResultOf<M>> : FixtureHandler<M>;

function project(world: MockWorld, projectId: string): void {
  if (!world.projectIds().includes(projectId)) throw new FixtureError(`Unknown project ${projectId}`, "not_selected");
}

/** A folder call names a project the device shares, as the desktop checks it. */
function folderProject(ctx: HandlerContext, projectId: string): void {
  project(ctx.world, projectId);
  if (!selected(ctx, projectId)) throw new FixtureError("This project is not shared with this device", "not_selected");
}

/** An opaque, id-free handle for one catalog item (FNV-1a, 2 rounds), like the real desktop's keyed hash. Mock only. */
export function selectionRef(kind: "project" | "mono", id: string): string {
  let out = "";
  for (const seed of [0x811c9dc5, 0x01000193]) {
    let hash = seed;
    for (const char of `${kind}\0${id}`) hash = Math.imul(hash ^ char.charCodeAt(0), 0x01000193) >>> 0;
    out += hash.toString(16).padStart(8, "0");
  }
  return `r${out}`;
}

/** A device narrowed to some projects or Monos never reaches the Chief. */
/** A read-only device never changes or reveals the vault (the transport refuses it first; this keeps the handler honest). */
function vaultGuard(ctx: HandlerContext): void {
  if (ctx.device.permission !== "control") throw new FixtureError("Read-only device", "read_only");
}

function chiefVisible(ctx: HandlerContext): boolean {
  return ctx.device.selection.projects === null && ctx.device.selection.monos === null;
}

/** The checks every `chief.*` call goes through: not narrowed, the Chief on, and Control for a change. */
function chiefGuard(ctx: HandlerContext, need: "read" | "control"): void {
  if (!chiefVisible(ctx)) throw new FixtureError("The Chief is not on this device's selection", "not_selected");
  if (need === "control" && ctx.device.permission === "read") throw new FixtureError("This device can only read", "read_only");
  if (!ctx.world.chief.enabled) throw new FixtureError("The Chief is off", "disabled");
}

/** The `chief.profile` answer, also the answer of `chief.update`. */
function chiefProfile(ctx: HandlerContext) {
  chiefGuard(ctx, "read");
  const { chief } = ctx.world;
  const model = chief.model ?? "example-model-1";
  return {
    enabled: chief.enabled,
    name: chief.name,
    mascot: chief.mascot,
    ...(chief.emoji ? { emoji: chief.emoji } : {}),
    color: chief.color,
    status: ctx.world.chiefCatalog()?.status ?? "idle",
    openCount: ctx.world.chiefExtra().openCount,
    allowWebSend: chief.allowWebSend,
    notifyOnDelivery: chief.notifyOnDelivery,
    harness: { id: "claude", model, ...(chief.effort ? { effort: chief.effort } : {}), ok: true, line: "Claude Code" },
  };
}

function selected(ctx: HandlerContext, projectId: string): boolean {
  return ctx.device.selection.projects === null || ctx.device.selection.projects.includes(projectId);
}

/** About 200 KB of fake text, larger than one Noise message, to exercise chunking. */
export const LARGE_FILE_PATH = "docs/large-fixture.txt";
export function largeText(bytes = 200_000): string {
  const line = "Example filler line for the chunking test, not real content.\n";
  return line.repeat(Math.ceil(bytes / line.length)).slice(0, bytes);
}

let fallback: MockTransfers | undefined;
/** The transfers of a handler call that has none (a test calling a handler directly). */
function fallbackTransfers(): MockTransfers {
  fallback ??= new MockTransfers();
  return fallback;
}

let fallbackShells: MockTerminals | undefined;
/** The terminals of a handler call that has none (a test calling a handler directly). */
function terminalsOf(ctx: HandlerContext): MockTerminals {
  fallbackShells ??= new MockTerminals();
  return ctx.terminals ?? fallbackShells;
}

const ACK = (sessionId?: string) => (sessionId === undefined ? {} : { sessionId });

/** Turns the cloud settings' refusals into the desktop's error frames. */
function cloudCall<T>(run: () => T): T {
  try {
    return run();
  } catch (error) {
    if (error instanceof CloudRefusal) throw new FixtureError(error.message, error.code);
    throw error;
  }
}

export const FIXTURE_HANDLERS: { [M in MethodName]: HandlerOf<M> } = {
  "conversation.read": (p, ctx) => {
    if (p.conversationId === CHIEF_CONVERSATION) chiefGuard(ctx, "read");
    return ctx.world.read(p.conversationId);
  },
  "conversation.older": (p, { world }) => {
    world.session(p.conversationId);
    return { turns: [], older: false };
  },
  // Every message of the mock has one tiny picture; the size asked for is ignored.
  "conversation.attachment": (p, { world }) => {
    world.session(p.conversationId);
    if (p.index > 0) throw new FixtureError("This message has no such attachment", "not_found");
    return { name: "example.png", mime: "image/jpeg", encoding: "base64", width: 8, height: 8, data: ATTACHMENT_JPEG_BASE64 };
  },
  "conversation.watch": (p, { world }) => {
    const frame = world.nextFrame(p.conversationId, world.newCursor());
    if (!frame) throw new FixtureError("No frame");
    return frame;
  },
  "conversation.send": (p, { world }) => world.send(p.conversationId, p.text, p.wake),
  // The mock holds no queue: every message a device names has left it.
  "conversation.waitingEdit": (p, { world }) => {
    world.session(p.conversationId);
    return { sessionId: p.conversationId, outcome: "gone" };
  },
  "conversation.waitingRemove": (p, { world }) => {
    world.session(p.conversationId);
    return { sessionId: p.conversationId, outcome: "gone" };
  },
  "conversation.waitingSend": (p, { world }) => {
    world.session(p.conversationId);
    return { sessionId: p.conversationId, outcome: "gone" };
  },

  "commands.list": (p, ctx) => {
    if (p.projectId !== undefined) folderProject(ctx, p.projectId);
    return { commands: ctx.world.commandList(p, ctx.device.permission === "read") };
  },
  "commands.run": (p, { world }) => world.runCommand(p),

  "models.list": () => ({
    harnesses: [
      { id: "claude", label: "Claude" },
      { id: "codex", label: "Codex" },
    ],
    models: [
      { id: "example-model-1", harness: "claude", name: "Example Model One", provider: "example", settings: [] },
      { id: "example-model-2", harness: "codex", name: "Example Model Two", provider: "example", settings: [] },
    ],
    runtimeModes: [
      { id: "supervised", label: "Supervised", hint: "Ask before each action" },
      { id: "auto-accept-edits", label: "Auto-accept edits", hint: "Accept file edits" },
      { id: "auto", label: "Auto", hint: "Run without asking" },
    ],
    accounts: [{ id: "example-account", provider: "claude", label: "Example account", isDefault: true }],
    current: { harness: "claude", model: "example-model-1", modelSettings: {}, runtimeMode: "supervised" },
  }),
  "accounts.usage": () => ({
    accounts: {
      "example-account": {
        status: { tone: "ok", label: "Active" },
        updatedAt: FIXTURE_NOW,
        stale: false,
        meters: [{ title: "Example window", usedPercent: 12, percent: 12, label: "12% used", reset: "in 3 hours" }],
      },
    },
  }),

  "session.configure": (p, { world }) => {
    if (p.compactWindow) world.session(p.conversationId).compactWindow = p.compactWindow;
    return ACK(p.conversationId);
  },
  "session.start": (p, { world }) => world.startSession(p),
  "session.resumeUsage": (p, { world }) => {
    world.resumeUsage(p.conversationId, p.wake);
    return ACK(p.conversationId);
  },
  "session.resumeUsageAtReset": (p, { world }) => {
    world.resumeUsage(p.conversationId, p.wake);
    return ACK(p.conversationId);
  },
  "session.answerQuestion": (p) => ACK(p.conversationId),
  "session.keepQuestionOpen": (p) => ACK(p.conversationId),
  "session.answerApproval": (p, { world }) => {
    world.answerApproval(p.conversationId, p.requestId);
    return ACK(p.conversationId);
  },
  "session.cancel": (p, { world }) => {
    world.session(p.conversationId).busy = false;
    return ACK(p.conversationId);
  },
  "session.rename": (p, { world }) => {
    world.session(p.conversationId).title = p.title;
    return ACK(p.conversationId);
  },
  "session.archive": (p, { world }) => {
    const s = world.session(p.conversationId);
    if (s.target.kind !== "local" && p.cloud === undefined) throw new FixtureError("Choose whether to keep the instance running or stop it");
    return ACK(p.conversationId);
  },
  "session.delete": (p, { world }) => {
    if (world.session(p.conversationId).target.kind !== "local") throw new FixtureError("Delete cloud sessions on the desktop", "unsupported_target");
    return ACK(p.conversationId);
  },
  "sessions.handoff": (p, { world }) => world.handoff(p.conversationId),

  "folder.create": (p, ctx) => {
    folderProject(ctx, p.projectId);
    return { folderId: ctx.world.createFolder(p.projectId, p.conversationIds, p.name) };
  },
  "folder.rename": (p, ctx) => {
    folderProject(ctx, p.projectId);
    ctx.world.renameFolder(p.projectId, p.folderId, p.name);
    return { folderId: p.folderId };
  },
  "folder.move": (p, ctx) => {
    folderProject(ctx, p.projectId);
    ctx.world.moveToFolder(p.projectId, p.conversationId, p.folderId);
    return { folderId: p.folderId };
  },
  "folder.delete": (p, ctx) => {
    folderProject(ctx, p.projectId);
    ctx.world.deleteFolder(p.projectId, p.folderId);
    return { folderId: p.folderId };
  },

  "project.changes": (p, { world }) => {
    project(world, p.projectId);
    return {
      branch: "example-branch",
      files: [
        {
          relative: "src/example.txt",
          status: "modified",
          additions: 1,
          deletions: 1,
          lines: [
            { kind: "hunk", text: "@@ -1 +1 @@", oldNumber: null, newNumber: null },
            { kind: "del", text: "old example line", oldNumber: 1, newNumber: null },
            { kind: "add", text: "new example line", oldNumber: null, newNumber: 1 },
          ],
        },
      ],
    };
  },
  "project.worktrees": (p, { world }) => {
    project(world, p.projectId);
    return { worktrees: [{ path: "/example/alpha", name: "main" }] };
  },
  "project.files": (p, { world }) => {
    project(world, p.projectId);
    return {
      entries: [
        { name: "src", isDir: true, ignored: false },
        { name: "docs", isDir: true, ignored: false },
        { name: "README.example.md", isDir: false, ignored: false },
      ],
    };
  },
  "project.file": (p, { world }) => {
    project(world, p.projectId);
    return { path: p.path, text: p.path === LARGE_FILE_PATH ? largeText() : "Example file text.\n", truncated: false };
  },
  "chat.mentionedFile": (p, { world }) => {
    // Mono chats (`mono:<id>`) exist as sessions of that id in a test world; the mention check is the fixture table.
    world.session(p.conversationId);
    try {
      return mentionedFile(p);
    } catch (error) {
      if (error instanceof MentionError) throw new FixtureError(error.message, error.code);
      throw error;
    }
  },
  "file.prepare": async (p, { world, device, transfers }) => {
    if (p.conversationId !== undefined) world.session(p.conversationId);
    return (transfers ?? fallbackTransfers()).prepare(p, device.permission === "control");
  },
  "project.search": (p, { world }) => {
    project(world, p.projectId);
    return { results: [{ path: "src/example.txt", name: "example.txt" }] };
  },
  "project.fileHighlight": () => ({ palette: [], lines: [], done: true }),
  "project.git": (p, { world }) => {
    project(world, p.projectId);
    return { branch: "example-branch", files: 1, remote: true, upstream: true, defaultBranch: "main", ahead: 0, behind: 0, pr: null };
  },
  "project.gitAction": (p, { world }) => {
    project(world, p.projectId);
    return { message: `Example ${p.action} done` };
  },

  "visual.dispatch": (p, { world }) => {
    const s = world.session(p.conversationId);
    if (s.id !== "sess-visual-controls" || p.itemId !== `${s.id}-v1` || p.documentId !== "interactive-deploys") throw new FixtureError("This visual is no longer available", "not_found");
    try {
      return world.visual.dispatch(p.handler, p.value);
    } catch (error) {
      throw new FixtureError(error instanceof Error ? error.message : "Invalid value for this visual control");
    }
  },
  "chief.profile": (_p, ctx) => chiefProfile(ctx),
  "chief.update": (p, ctx) => {
    chiefGuard(ctx, "control");
    ctx.world.updateChief(p);
    return chiefProfile(ctx);
  },
  "chief.proposals": (_p, ctx) => {
    chiefGuard(ctx, "read");
    return { enabled: ctx.world.chief.enabled, ...ctx.world.chiefExtra() };
  },
  "chief.machines": (_p, ctx) => {
    if (!ctx.world.chief.supported) throw new FixtureError("This desktop does not know this method", "unsupported");
    if (!chiefVisible(ctx)) throw new FixtureError("The Chief is not on this device's selection", "not_selected");
    if (!ctx.world.chief.enabled) return { enabled: false };
    return { enabled: true, machines: structuredClone(ctx.world.chief.machines ?? []) };
  },
  "chief.proposal.send": (p, ctx) => {
    chiefGuard(ctx, "control");
    if (!ctx.world.chief.allowWebSend) throw new FixtureError("Allow Send from the web is off on the desktop", "disabled");
    return { proposal: ctx.world.sendChiefProposal(p.proposalId, p.expectedInstruction, p.instruction) };
  },
  "chief.proposal.edit": (p, ctx) => {
    chiefGuard(ctx, "control");
    return { proposal: ctx.world.editChiefProposal(p.proposalId, p.instruction) };
  },
  "chief.proposal.cancel": (p, ctx) => {
    chiefGuard(ctx, "control");
    return { proposal: ctx.world.cancelChiefProposal(p.proposalId) };
  },
  "mono.document": (p) => ({ id: p.documentId, title: "Example document", kind: "note" }),
  "mono.profile": (p) => ({ id: p.monoId, name: "Example Mono", hardRules: MOCK_HARD_RULES, ...(p.monoId === MONO_EMOJI_FIXTURE_MONO_ID ? { resetFiles: { label: "Claude Code", supported: true } } : {}) }),
  // The mock has no open browser card; an answer is acknowledged like the desktop's.
  "mono.browserApprovals": () => ({ cards: [], remoteApprovals: false }),
  "mono.answerBrowserApproval": () => ({ ok: true as const }),
  "mono.emoji": (p) => {
    if (p.hash !== MONO_EMOJI_FIXTURE_HASH) throw new FixtureError("No such emoji", "not_found");
    return { hash: p.hash, mime: "image/png", encoding: "base64", data: MONO_EMOJI_PNG_BASE64 };
  },
  "mono.file": (p) => ({ text: `Example ${p.file} text.`, hash: "example-hash-0001" }),
  "mono.actionLog": () => mockMonoActionLog(),
  "mono.board": () => mockMonoBoard(),
  "mono.boardUpdate": () => mockMonoBoard(),
  "mono.runAction": () => ({ queued: true as const, messageId: "message-example-0001" }),
  "mono.create": () => ({ monoId: "mono-created" }),
  "mono.update": () => ({}),
  "mono.saveFile": () => ({ hash: "example-hash-0002" }),
  // A real desktop checks the ticket with the Worker for a web device; the mock cannot, so any non-empty ticket passes.
  "mono.reset": (p) => {
    if (p.ticket === undefined || p.ticket === "") throw new FixtureError("Confirm with your passkey to reset the conversation", "fresh_required");
    return {};
  },
  // The mock keeps its Monos: it only answers like a desktop, which needs a ticket.
  "mono.delete": (p) => {
    if (p.ticket === undefined || p.ticket === "") throw new FixtureError("Confirm with your passkey to delete the Mono", "fresh_required");
    return {};
  },
  // The mock keeps no browser setting: it answers like a desktop whose browser is off, and a raise without a ticket
  // is refused like the desktop's (`fresh_required`).
  "mono.browserSettings": (p) => mockBrowserSettings(p.monoId),
  "mono.browserUpdate": (p) => {
    const raises = p.enabled === true || p.profileId !== undefined || p.trust === "act" || p.trust === "full-auto" || (p.removeBlocked?.length ?? 0) > 0 || (p.addAllowed?.length ?? 0) > 0;
    if (raises && (p.ticket === undefined || p.ticket === "")) throw new FixtureError("Confirm with your passkey again", "fresh_required");
    if (p.trust === "full-auto" && p.confirmFullAuto !== true) throw new FixtureError("Confirm the Full auto warning first", "forbidden");
    return mockBrowserSettings(p.monoId);
  },

  // The shared vault, in memory on the world. Values never leave `vault.reveal`. Reveal, remove and a change of site or
  // value need a ticket: the mock cannot check it with the Worker, so any non-empty ticket passes (like `mono.reset`).
  "vault.list": (_p, ctx) => ({ entries: ctx.world.vault.list() }),
  "vault.add": (p, ctx) => {
    vaultGuard(ctx);
    return { added: ctx.world.vault.add(p) };
  },
  "vault.update": (p, ctx) => {
    vaultGuard(ctx);
    if ((p.origin !== undefined || p.value !== undefined) && !p.ticket) {
      throw new FixtureError("Confirm with your passkey to change a site or a value", "fresh_required");
    }
    const { ticket: _ticket, ...change } = p;
    return { updated: ctx.world.vault.update(change) };
  },
  "vault.remove": (p, ctx) => {
    vaultGuard(ctx);
    if (!p.ticket) throw new FixtureError("Confirm with your passkey to remove an entry", "fresh_required");
    return { removed: ctx.world.vault.remove(p.name) };
  },
  "vault.reveal": (p, ctx) => {
    vaultGuard(ctx);
    if (p.ticket === undefined || p.ticket === "") throw new FixtureError("Confirm with your passkey to reveal a value", "fresh_required");
    return { value: ctx.world.vault.value(p.name) };
  },

  "workspace.list": (_p, ctx) => {
    const { world } = ctx;
    const visible = (id: string) => selected(ctx, id);
    return {
      projects: world.projects().filter((p) => visible(p.id)).map((p) => ({ ...p })),
      monos: world.monos().filter((m) => ctx.device.selection.monos === null || ctx.device.selection.monos.includes(m.id)).map((m) => ({ ...m, projectIds: [...m.projectIds] })),
      sessions: world.visibleSessions().filter((s) => !isMonoConversation(s.id) && visible(s.projectId)).map((s) => world.card(s)),
      folders: world.folders.flatMap((f) => (visible(f.projectId) ? [world.folderCard(f, () => true)] : [])).filter((f) => f !== null),
      monoTools: true,
      monoFiles: true,
      push: true,
      // A device narrowed to some projects or Monos gets no `chief` key at all.
      ...(chiefVisible(ctx) && world.chiefCatalog() ? { chief: world.chiefCatalog() } : {}),
    };
  },
  "sessions.list": (p, ctx) => {
    const { world } = ctx;
    const all = world
      .visibleSessions()
      .filter((s) => !isMonoConversation(s.id) && s.projectId === p.projectId && selected(ctx, s.projectId))
      .filter((s) => !p.query || s.title.toLowerCase().includes(p.query.toLowerCase()))
      .filter((s) => p.since === undefined || s.updatedAt >= p.since);
    const offset = p.offset ?? 0;
    const limit = p.limit ?? 30;
    return { sessions: all.slice(offset, offset + limit).map((s) => world.card(s)), hasMore: offset + limit < all.length };
  },
  "device.leave": () => ({}),
  "device.push": () => ({}),
  "device.enroll": () => ({}),
  // A real desktop spends the ticket at the Worker and decides on its own pending list; the mock keeps none, so a
  // non-empty ticket passes and an empty one is refused like the desktop's (`fresh_required`).
  "device.confirm": (p) => {
    if (p.ticket === "") throw new FixtureError("Confirm with your passkey to approve this device", "fresh_required");
    return {};
  },
  "device.deny": (p) => {
    if (p.ticket === "") throw new FixtureError("Ask again to deny this device", "fresh_required");
    return {};
  },
  "device.selection": (p, { world, device }) => {
    const current = device.selection;
    const projectCatalog = world.projects();
    const monoCatalog = world.monos();
    // Resolve refs over the whole catalog; an unknown ref fails the call, like the real desktop.
    const resolve = (kind: "project" | "mono", refs: string[] | undefined, catalog: readonly { id: string }[]): string[] => {
      const ids = new Map(catalog.map((item) => [selectionRef(kind, item.id), item.id]));
      return (refs ?? []).map((ref) => {
        const id = ids.get(ref);
        if (id === undefined) throw new FixtureError("That item is not on this desktop any more", "not_found");
        return id;
      });
    };
    const addProjects = resolve("project", p.addProjects, projectCatalog);
    const addMonos = resolve("mono", p.addMonos, monoCatalog);
    const merge = (base: string[] | null | undefined, now: string[] | null, add: string[]): string[] | null => {
      // Like the real desktop: an explicit id list only narrows (it is intersected with the current selection).
      const start = base === undefined ? now : base === null || now === null ? base : base.filter((id) => now.includes(id));
      return start === null ? null : [...new Set([...start, ...add])];
    };
    const nextProjects = merge(p.projects, current.projects, addProjects);
    const nextMonos = merge(p.monos, current.monos, addMonos);
    const widens = (next: string[] | null, now: string[] | null): boolean => now !== null && (next === null || next.some((id) => !now.includes(id)));
    if (widens(nextProjects, current.projects) || widens(nextMonos, current.monos)) {
      // A real desktop checks the ticket with the Worker; the mock cannot, so any non-empty ticket passes.
      if (device.permission === "read") throw new FixtureError("This device can only read", "read_only");
      if (p.ticket === undefined || p.ticket === "") throw new FixtureError("Confirm with your passkey to add projects", "fresh_required");
    }
    current.projects = nextProjects;
    current.monos = nextMonos;
    const entry = (kind: "project" | "mono", item: { id: string; name: string }, list: string[] | null) => {
      const shared = list === null || list.includes(item.id);
      return { ref: selectionRef(kind, item.id), name: item.name, shared, ...(shared ? { id: item.id } : {}) };
    };
    return {
      projects: current.projects,
      monos: current.monos,
      available: {
        projects: projectCatalog.map((item) => entry("project", item, current.projects)),
        monos: monoCatalog.map((item) => entry("mono", item, current.monos)),
      },
      canWiden: device.permission === "control",
    };
  },

  "cloud.instances": (_p, { world }) => ({
    instances: [...world.instances.values()].map((i) => ({
      kind: i.kind,
      instance: i.instance,
      displayName: i.displayName,
      state: i.state,
      rawState: i.rawState,
      lastUsedAt: i.lastUsedAt,
      sessions: [...world.sessions.values()]
        .filter((s) => s.target.instance === i.instance)
        .map((s) => ({ sessionId: s.id, title: s.title, busy: s.busy })),
      costEstimatePerHour: i.costEstimatePerHour,
      ...(i.stopReport ? { stopReport: i.stopReport } : {}),
    })),
    backends: [
      { kind: "codespace", ready: true },
      { kind: "sandbox", ready: true },
    ],
    otherCount: 2,
  }),
  "cloud.startOptions": (p, { world }) => {
    project(world, p.projectId);
    return {
      backends: [
        { kind: "codespace", ready: true },
        { kind: "sandbox", ready: true },
      ],
      branches: ["main", "example-branch"],
      machines: [{ id: "example-machine-small", name: "Example 2-core" }],
      sizes: [
        { id: "small", name: "Small" },
        { id: "large", name: "Large" },
      ],
    };
  },
  "cloud.stop": (p, { world }) => world.stop(p),
  "cloud.resume": (p, { world }) => world.resume(p.sessionId),
  "cloud.retryStart": (p, { world }) => world.retryStart(p.sessionId),
  "cloud.keepRunning": (p, { world }) => world.keepRunning(p.sessionId),
  "cloud.moveToCloud": (p, { world }) => world.startMove(p.sessionId, true),
  "cloud.moveToLocal": (p, { world }) => world.startMove(p.sessionId, false),
  "cloud.cancelMove": (p, { world }) => world.cancelMove(p.sessionId),
  "terminal.open": async (p, ctx) => {
    folderProject(ctx, p.projectId);
    const name = ctx.world.projects().find((project) => project.id === p.projectId)?.name ?? p.projectId;
    return terminalsOf(ctx).open(ctx.device.fingerprint, p, name);
  },
  "terminal.read": (p, ctx) => terminalsOf(ctx).read(ctx.device.fingerprint, p),
  "terminal.write": (p, ctx) => terminalsOf(ctx).write(ctx.device.fingerprint, p),
  "terminal.resize": (p, ctx) => terminalsOf(ctx).resize(ctx.device.fingerprint, p),
  "terminal.close": (p, ctx) => terminalsOf(ctx).close(ctx.device.fingerprint, p),
  "desktop.updateStatus": (_p, { world }) => world.updateStatus(),
  "desktop.update": (p, { world }) => world.update(p.confirm === true),
  "cloudSettings.get": (_p, { world }) => world.cloudSettings.state(),
  "cloudSettings.update": (p, { world }) => cloudCall(() => world.cloudSettings.update(p)),
  "cloudSettings.removePlan": (p, { world }) => cloudCall(() => world.cloudSettings.removePlan(p.accountId)),
  "cloudSettings.removeAccount": (p, { world }) => cloudCall(() => world.cloudSettings.removeAccount(p.accountId, p.planId, p.deleteSandboxes)),
  "workflows.list": (_p, { world }) => workflowsList(world.now()),
  // A calm machine with one heavy build, so the footer chip and its list have something to show.
  "host.health": (_p, { world }) => ({
    cpuPercent: 34.2,
    memory: { usedBytes: 9_400_000_000, totalBytes: 17_179_869_184 },
    load: [2.1, 1.8, 1.6],
    highUsage: { active: false, reasons: [] },
    processes: [...world.sessions.keys()]
      .filter((id) => !id.startsWith("mono:"))
      .slice(0, 1)
      .map((sessionId) => ({ pid: 4242, name: "cargo", sessionId, cpuPercent: 180.5, memoryBytes: 900_000_000, agent: false })),
    intervalMs: 3000,
  }),
  "workflows.runs": (p, { world }) => workflowRuns(p.workflowId, world.now(), [...world.sessions.keys()].filter((id) => !id.startsWith("mono:")).slice(0, 2)),
};
