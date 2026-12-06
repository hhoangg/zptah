// The desktop's Settings > Cloud as the web may see and change it (`cloudSettings.*`). The mock holds
// the same rules as the host: an allow-list of update keys, no token anywhere (not in a param, not in a
// result), and a removal that is planned first and applied only for the plan the user was shown.
import type { CloudSettingsState } from "@monoptah/protocol";

/** A removal plan as the desktop answers it (the protocol type is open-ended, so the fields are spelled out). */
export type CloudRemovalPlan = {
  planId: string;
  accountId: string;
  dockerId: string;
  lines: string[];
  projects: string[];
  live: { name: string; state: string }[];
  unchecked: string[];
  stale: string[];
  checkError: string | null;
};

type AccountStatus = "valid" | "revoked" | "missing_scope" | "unchecked";

const STATUS_LABELS: Record<AccountStatus, string> = {
  valid: "Cloud Sandboxes access",
  revoked: "Token revoked or expired",
  missing_scope: "Missing Cloud Sandboxes access",
  unchecked: "Not checked yet",
};

export const CLOUD_NOTICE =
  "Your MCP secrets will be copied to your cloud workspaces. They will be visible to the agent, to every MCP server and to every command the agent runs there. MCP servers that use OAuth sign-in are not copied with a sign-in: sign in to them in the cloud.";

/** `cloudSettings.update` keys a remote device may send; everything else is `forbidden`. */
export const CLOUD_UPDATE_KEYS = ["copyClaudeSetup", "copyInstructions", "acknowledgeNotice", "projectId", "defaultBackend", "dockerAccount", "codespace"] as const;
export const CODESPACE_KEYS = ["baseRef", "devcontainerPath", "machine", "idleTimeoutMinutes"] as const;
const IDLE_MIN = 5;
const IDLE_MAX = 240;

interface Account {
  id: string;
  dockerId: string;
  status: AccountStatus;
}
interface Live {
  name: string;
  id: string;
  state: string;
}
interface CloudProject {
  projectId: string;
  name: string;
  defaultBackend: "codespace" | "sandbox";
  sandboxConfigured: boolean;
  dockerAccount: string | null;
  codespace: { baseRef: string; devcontainerPath: string; machine: string | null; idleTimeoutMinutes: number };
}

/** A refusal with the desktop's code; the mock desktop maps it onto the error frame. */
export class CloudRefusal extends Error {
  readonly code: "forbidden" | undefined;
  constructor(message: string, code?: "forbidden") {
    super(message);
    this.code = code;
  }
}

/** True when `value`, at any depth, is a string that looks like a token. The host refuses these too. */
function carriesToken(value: unknown): boolean {
  if (typeof value === "string") return /(dckr_pat_|ghp_|gho_|github_pat_|sk-[a-z0-9])/i.test(value);
  if (Array.isArray(value)) return value.some(carriesToken);
  if (value !== null && typeof value === "object") return Object.values(value).some(carriesToken);
  return false;
}

/** The allow-list check, run before the params are read. Throws `forbidden` for any other key. */
export function checkCloudUpdateKeys(params: unknown): void {
  if (params === null || typeof params !== "object") return;
  const map = params as Record<string, unknown>;
  if (Object.keys(map).some((key) => !(CLOUD_UPDATE_KEYS as readonly string[]).includes(key))) throw new CloudRefusal("This action is not available from the web", "forbidden");
  const codespace = map.codespace;
  if (codespace !== null && typeof codespace === "object" && Object.keys(codespace).some((key) => !(CODESPACE_KEYS as readonly string[]).includes(key))) {
    throw new CloudRefusal("This action is not available from the web", "forbidden");
  }
  if (carriesToken(params)) throw new CloudRefusal("This action is not available from the web", "forbidden");
}

/** The confirmation lines of the native dialog, one per consequence. */
export function removalLines(dockerId: string, plan: Omit<CloudRemovalPlan, "planId" | "accountId" | "dockerId" | "lines">): string[] {
  const noun = (n: number, word: string) => (n === 1 ? `1 ${word}` : `${n} ${word}${word === "sandbox" ? "es" : "s"}`);
  const lines: string[] = [];
  if (plan.projects.length > 0) lines.push(`${noun(plan.projects.length, "project")} will be reset to no Docker account: ${plan.projects.join(", ")}.`);
  if (plan.live.length > 0) {
    lines.push(
      `${noun(plan.live.length, "sandbox")} still ${plan.live.length === 1 ? "exists" : "exist"} on the cloud: ${plan.live.map((s) => s.name).join(", ")}. They keep running and billing under ${dockerId} and can no longer be managed from zptah. Delete them first to avoid that.`,
    );
  }
  if (plan.unchecked.length > 0) {
    lines.push(`Could not check the cloud, so these sandboxes may still exist and keep billing under ${dockerId}: ${plan.unchecked.join(", ")}.${plan.checkError ? ` (${plan.checkError})` : ""}`);
  }
  const records = plan.live.length + plan.unchecked.length + plan.stale.length;
  if (records > 0) lines.push(`${noun(records, "sandbox record")} and their sessions are removed from zptah.`);
  lines.push(`The stored token of ${dockerId} is deleted.`);
  return lines;
}

export class MockCloudSettings {
  copyEnabled = false;
  copyInstructions = true;
  noticeAccepted = false;
  github = { signedIn: true, user: "octocat" as string | null, codespaceScope: true };
  accounts: Account[] = [
    { id: "da-alice", dockerId: "alice", status: "valid" },
    { id: "da-bob", dockerId: "bob-ci", status: "revoked" },
  ];
  projects: CloudProject[] = [
    {
      projectId: "proj-alpha",
      name: "Example Alpha",
      defaultBackend: "sandbox",
      sandboxConfigured: true,
      dockerAccount: "da-alice",
      codespace: { baseRef: "", devcontainerPath: "", machine: null, idleTimeoutMinutes: 30 },
    },
    {
      projectId: "proj-beta",
      name: "Example Beta",
      defaultBackend: "codespace",
      sandboxConfigured: false,
      dockerAccount: null,
      codespace: { baseRef: "main", devcontainerPath: ".devcontainer/devcontainer.json", machine: "basicLinux32gb", idleTimeoutMinutes: 60 },
    },
  ];
  /** Sandboxes the cloud lists per account id, and records of ones it no longer lists. */
  live = new Map<string, Live[]>([["da-alice", [{ name: "box-alpha-1", id: "sbx-1", state: "running" }]]]);
  stale = new Map<string, string[]>();
  /** Set to make the next sandbox listing fail (the plan then reports `unchecked`). */
  listError: string | undefined;
  /** Every accepted change, as the host's audit line would name it (no values). */
  readonly audit: string[] = [];
  /** True models a device limited to some projects: the state says `scoped`. */
  scoped = false;
  /** A test sets this to run once between a plan and its apply (something new appears). */
  beforeApply: (() => void) | undefined;

  #planCounter = 0;
  #plans = new Map<string, { planId: string; plan: CloudRemovalPlan }>();

  state(): CloudSettingsState {
    return {
      copyClaudeSetup: { enabled: this.copyEnabled, instructions: this.copyInstructions, noticeAccepted: this.noticeAccepted, notice: CLOUD_NOTICE },
      github: { ...this.github },
      dockerAccounts: this.accounts.map((a) => ({
        id: a.id,
        dockerId: a.dockerId,
        status: a.status,
        statusLabel: STATUS_LABELS[a.status],
        expiresAt: null,
        usedBy: [
          ...this.projects.filter((p) => p.dockerAccount === a.id).map((p) => p.name),
          ...(this.live.get(a.id) ?? []).map((s) => `sandbox ${s.name}`),
        ],
      })),
      projects: this.projects.map((p) => ({ ...p, codespace: { ...p.codespace } })),
      codespaceIdleMinutes: { min: IDLE_MIN, max: IDLE_MAX },
      scoped: this.scoped,
    };
  }

  update(params: Record<string, unknown>): CloudSettingsState {
    checkCloudUpdateKeys(params);
    const p = params as {
      copyClaudeSetup?: boolean;
      copyInstructions?: boolean;
      acknowledgeNotice?: boolean;
      projectId?: string;
      defaultBackend?: "codespace" | "sandbox";
      dockerAccount?: string | null;
      codespace?: { baseRef?: string; devcontainerPath?: string; machine?: string | null; idleTimeoutMinutes?: number };
    };
    const touchesProject = p.defaultBackend !== undefined || p.dockerAccount !== undefined || p.codespace !== undefined;
    let project: CloudProject | undefined;
    if (touchesProject || p.projectId !== undefined) {
      project = this.projects.find((x) => x.projectId === p.projectId);
      if (!project) throw new CloudRefusal("Project is no longer available");
    }
    // Validate everything first so a refusal changes nothing.
    if (p.copyClaudeSetup === true && !this.copyEnabled && !this.noticeAccepted && p.acknowledgeNotice !== true) {
      throw new CloudRefusal("Read and accept the notice before turning on Copy my Claude setup");
    }
    if (p.dockerAccount !== undefined && p.dockerAccount !== null) {
      if (!project?.sandboxConfigured) throw new CloudRefusal("This project has no Docker sandbox settings yet. Set them up on the desktop first.");
      if (!this.accounts.some((a) => a.id === p.dockerAccount)) throw new CloudRefusal("Unknown Docker account");
    }
    if (p.dockerAccount === null && !project?.sandboxConfigured) throw new CloudRefusal("This project has no Docker sandbox settings yet. Set them up on the desktop first.");
    const cs = p.codespace;
    if (cs) {
      if (cs.idleTimeoutMinutes !== undefined && !(cs.idleTimeoutMinutes >= IDLE_MIN && cs.idleTimeoutMinutes <= IDLE_MAX)) {
        throw new CloudRefusal(`Stop when idle must be between ${IDLE_MIN} and ${IDLE_MAX} minutes.`);
      }
      if (cs.machine?.trim() && !/^[A-Za-z0-9_-]{1,64}$/.test(cs.machine.trim())) throw new CloudRefusal("The machine type contains invalid characters.");
      if (cs.devcontainerPath?.trim() && (cs.devcontainerPath.trim().startsWith("/") || cs.devcontainerPath.includes(".."))) {
        throw new CloudRefusal("The devcontainer path must be relative to the repository root.");
      }
      if (cs.baseRef?.trim() && /[\s~^:?*[\\]/.test(cs.baseRef.trim())) throw new CloudRefusal("The base branch contains invalid characters.");
    }
    const changed: string[] = [];
    if (p.copyClaudeSetup !== undefined) {
      if (p.copyClaudeSetup && !this.noticeAccepted) this.noticeAccepted = true;
      this.copyEnabled = p.copyClaudeSetup;
      changed.push("copyClaudeSetup");
    } else if (p.acknowledgeNotice === true) {
      this.noticeAccepted = true;
    }
    if (p.copyInstructions !== undefined) {
      this.copyInstructions = p.copyInstructions;
      changed.push("copyInstructions");
    }
    if (project) {
      if (p.defaultBackend !== undefined) {
        project.defaultBackend = p.defaultBackend;
        changed.push("defaultBackend");
      }
      if (p.dockerAccount !== undefined) {
        project.dockerAccount = p.dockerAccount;
        changed.push("dockerAccount");
      }
      if (cs) {
        if (cs.baseRef !== undefined) project.codespace.baseRef = cs.baseRef.trim();
        if (cs.devcontainerPath !== undefined) project.codespace.devcontainerPath = cs.devcontainerPath.trim();
        if (cs.machine !== undefined) project.codespace.machine = cs.machine?.trim() ? cs.machine.trim() : null;
        if (cs.idleTimeoutMinutes !== undefined) project.codespace.idleTimeoutMinutes = cs.idleTimeoutMinutes;
        changed.push("codespace");
      }
    }
    this.audit.push(`cloudSettings.update ${changed.join(",")}`);
    return this.state();
  }

  #currentPlan(account: Account): Omit<CloudRemovalPlan, "planId"> {
    const projects = this.projects.filter((p) => p.dockerAccount === account.id).map((p) => p.name);
    const stale = this.stale.get(account.id) ?? [];
    const liveAll = this.live.get(account.id) ?? [];
    const base = {
      accountId: account.id,
      dockerId: account.dockerId,
      projects,
      live: this.listError ? [] : liveAll.map((s) => ({ name: s.name, state: s.state })),
      unchecked: this.listError ? liveAll.map((s) => s.name) : [],
      stale,
      checkError: this.listError ?? null,
    };
    return { ...base, lines: removalLines(account.dockerId, base) };
  }

  removePlan(accountId: string): CloudRemovalPlan {
    const account = this.accounts.find((a) => a.id === accountId);
    if (!account) throw new CloudRefusal("Unknown Docker account");
    const plan: CloudRemovalPlan = { planId: `plan-${++this.#planCounter}`, ...this.#currentPlan(account) };
    this.#plans.set(accountId, { planId: plan.planId, plan });
    return plan;
  }

  removeAccount(accountId: string, planId: string, deleteSandboxes: boolean): { outcome: "done"; deleted: string[]; forgotten: number; projectsReset: number } | { outcome: "changed"; plan: CloudRemovalPlan } {
    const account = this.accounts.find((a) => a.id === accountId);
    if (!account) throw new CloudRefusal("Unknown Docker account");
    const kept = this.#plans.get(accountId);
    if (!kept || kept.planId !== planId) throw new CloudRefusal("Plan again");
    this.beforeApply?.();
    const fresh = this.#currentPlan(account);
    const known = new Set([...kept.plan.live.map((s) => s.name), ...kept.plan.unchecked, ...kept.plan.stale]);
    const newer =
      fresh.projects.some((n) => !kept.plan.projects.includes(n)) ||
      [...fresh.live.map((s) => s.name), ...fresh.unchecked, ...fresh.stale].some((n) => !known.has(n));
    if (newer) {
      this.#plans.delete(accountId);
      return { outcome: "changed", plan: this.removePlan(accountId) };
    }
    if (deleteSandboxes && fresh.checkError) throw new CloudRefusal("Could not list the sandboxes of this account, so none were deleted. Try again, or remove the account without deleting them.");
    const deleted = deleteSandboxes ? fresh.live.map((s) => s.name) : [];
    const records = fresh.live.length + fresh.unchecked.length + fresh.stale.length;
    for (const p of this.projects) if (p.dockerAccount === accountId) p.dockerAccount = null;
    this.accounts = this.accounts.filter((a) => a.id !== accountId);
    this.live.delete(accountId);
    this.stale.delete(accountId);
    this.#plans.delete(accountId);
    this.audit.push("cloudSettings.removeAccount");
    return { outcome: "done", deleted, forgotten: records, projectsReset: fresh.projects.length };
  }
}
