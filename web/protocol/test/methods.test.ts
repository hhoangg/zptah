import { describe, expect, it } from "vitest";
import {
  METHODS,
  METHOD_CLASSES,
  METHOD_LIST,
  FolderCardSchema,
  MonoProfileResultSchema,
  SessionCardSchema,
  SessionStartTargetSchema,
  RuntimeModeSchema,
  classify,
  isMethodName,
  isSafeTerminalSubdir,
  REQUEST_TIMEOUT_BY_METHOD,
  TERMINAL_EXIT_REASONS,
  TERMINAL_READ_MAX_WAIT_MS,
  TERMINAL_READ_TIMEOUT_SLACK_MS,
  type MethodName,
} from "../src/index.ts";
import { readText } from "./helpers.ts";

const turn = { id: "t1", items: [{ type: "text", id: "a", text: "Hello" }], completedAt: 1 };
const chiefProposal = {
  id: "p_0000abcd",
  createdAt: 1,
  route: { type: "viaMono", monoId: "m1", monoName: "Ada" },
  sessionNumber: 3,
  sessionTitle: "Fix login",
  project: "app",
  branch: "main",
  instruction: "Run the tests",
  notes: ["sessionBusy"],
  state: "awaitingOwner",
  open: true,
  kind: "command",
};
const session = {
  id: "s1",
  projectId: "p1",
  title: "Fix the build",
  harness: "claude",
  model: "claude:opus",
  branch: "main",
  runtimeMode: "supervised",
  updatedAt: 1_700_000_000,
  target: { kind: "codespace", instance: "cs-1", state: "available" },
  cloudState: "available",
};
const Ok = { sessionId: "s1" };
const cloud = {
  kind: "codespace",
  instance: "cs-1",
  state: "starting",
  startup: { steps: [{ id: "create", status: "done", startedAt: 1, finishedAt: 2 }], current: "provision" },
};

/** One realistic params and result per method. The type makes a missing entry a compile error. */
const fixtures: Record<MethodName, { params: unknown; result: unknown }> = {
  "conversation.read": {
    params: { conversationId: "s1" },
    result: { id: "s1", messages: [], turns: [turn], busy: false, usageLimit: null, older: true, question: null, cloud, approvals: [{ requestId: "3", label: "Run npm test", detail: "npm test" }] },
  },
  "conversation.waitingEdit": { params: { conversationId: "s1", messageId: "m1", version: "0a1b", text: "Later" }, result: { sessionId: "s1", outcome: "done" } },
  "conversation.waitingRemove": { params: { conversationId: "s1", messageId: "m1", version: "0a1b" }, result: { sessionId: "s1", outcome: "gone" } },
  "conversation.waitingSend": { params: { conversationId: "s1", messageId: "m1", version: "0a1b" }, result: { sessionId: "s1", outcome: "alreadySent" } },
  "conversation.older": { params: { conversationId: "s1", before: "t1", limit: 20 }, result: { turns: [turn], older: false } },
  "conversation.attachment": {
    params: { conversationId: "s1", turnId: "t1", itemId: "r1", index: 0, maxSide: 288 },
    result: { name: "a.png", mime: "image/jpeg", encoding: "base64", width: 288, height: 120, data: "AAAA" },
  },
  "conversation.watch": {
    params: { conversationId: "s1", tail: 3, from: "t1", incremental: true },
    result: { usageLimit: null, busy: true, older: false, order: ["t1"], turns: [turn] },
  },
  "conversation.send": {
    params: { conversationId: "s1", text: "Please continue", attachments: [{ name: "a.png", mimeType: "image/png", data: "iVBORw0KGgo=" }] },
    result: { sessionId: "s1", wake: true, queued: true },
  },
  "commands.list": {
    params: { conversationId: "s1" },
    result: {
      commands: [
        { id: "plan", kind: "builtin", label: "Plan mode", detail: "Review a plan before building", icon: "plan", available: true, mode: true, active: false },
        { id: "compact", kind: "builtin", label: "Compact context", detail: "Free space", icon: "compact", available: false, reason: "Send a message first", mode: false, active: false },
        { id: "lint", kind: "skill", label: "lint", detail: "Lint the project", icon: "skill", available: true, mode: false, active: false },
      ],
    },
  },
  "commands.run": { params: { conversationId: "s1", command: "plan", enabled: true }, result: { command: "plan", active: true } },
  "models.list": {
    params: { conversationId: "s1" },
    result: {
      harnesses: [{ id: "claude", label: "Claude Code" }],
      models: [{ id: "claude:opus", harness: "claude", name: "Opus", settings: [{ id: "effort", label: "Effort", kind: "select", value: "high", options: [{ value: "high", label: "High" }] }] }],
      runtimeModes: [{ id: "supervised", label: "Supervised", hint: "Ask before edits" }],
      accounts: [{ id: "default", provider: "claude", label: "Personal", isDefault: true }],
      selectedAccounts: { claude: "default" },
      current: { harness: "claude", model: "claude:opus", modelSettings: { effort: "high" }, runtimeMode: "full-access" },
    },
  },
  "accounts.usage": {
    params: { provider: "claude" },
    result: { accounts: { default: { status: { tone: "ready", label: "Ready", detail: "ok" }, updatedAt: 1, stale: false, meters: [{ title: "5h", usedPercent: 10, percent: 10, label: "10% used", reset: "in 2h" }] } } },
  },
  "session.configure": { params: { conversationId: "s1", harness: "claude", model: "claude:opus", modelSettings: { effort: "high" }, runtimeMode: "auto-accept-edits", compactWindow: "full" }, result: Ok },
  "session.start": { params: { projectId: "p1", text: "Add a test", harness: "claude", runtimeMode: "supervised", workspaceMode: "worktree" }, result: Ok },
  "session.resumeUsage": { params: { conversationId: "s1", token: "tok" }, result: Ok },
  "session.resumeUsageAtReset": { params: { conversationId: "s1", token: "tok", enabled: true }, result: Ok },
  "session.answerQuestion": {
    params: { conversationId: "s1", requestId: 4, reply: { kind: "answered", answers: { q1: ["o1"] }, custom: { q2: "text" } } },
    result: Ok,
  },
  "session.keepQuestionOpen": { params: { conversationId: "s1", requestId: 4 }, result: Ok },
  "session.answerApproval": { params: { conversationId: "s1", requestId: "3", decision: "allow" }, result: Ok },
  "session.cancel": { params: { conversationId: "s1" }, result: Ok },
  "session.rename": { params: { conversationId: "s1", title: "New title" }, result: Ok },
  "session.archive": { params: { conversationId: "s1", cloud: "stop" }, result: Ok },
  "session.delete": { params: { conversationId: "s1" }, result: Ok },
  "sessions.handoff": { params: { conversationId: "s1" }, result: { sessionId: "s2" } },
  "folder.create": { params: { projectId: "p1", conversationIds: ["s1", "s2"], name: "Docs" }, result: { folderId: "f1" } },
  "folder.rename": { params: { projectId: "p1", folderId: "f1", name: "Specs" }, result: { folderId: "f1" } },
  "folder.move": { params: { projectId: "p1", conversationId: "s1", folderId: null }, result: { folderId: null } },
  "folder.delete": { params: { projectId: "p1", folderId: "f1" }, result: { folderId: "f1" } },
  "project.changes": {
    params: { projectId: "p1" },
    result: { branch: "main", files: [{ relative: "src/a.ts", status: "modified", additions: 1, deletions: 0, staged: false, unstaged: true, lines: [{ kind: "add", text: "x", oldNumber: null, newNumber: 1 }] }] },
  },
  "project.worktrees": { params: { projectId: "p1" }, result: { worktrees: [{ path: "/w/a", name: "feature" }] } },
  "project.files": { params: { projectId: "p1", path: "src" }, result: { entries: [{ name: "a.ts", isDir: false, ignored: false }] } },
  "project.file": { params: { projectId: "p1", path: "src/a.ts" }, result: { path: "src/a.ts", text: "x", truncated: false } },
  "chat.mentionedFile": {
    params: { conversationId: "s1", path: "docs/report.html", asset: "img/a.png", offset: 0, source: false },
    result: { path: "/work/app/docs/report.html", name: "report.html", size: 12, kind: "html", encoding: "utf8", data: "<p></p>", offset: 0, total: 7, assets: ["img/a.png"], project: { projectId: "p1", path: "docs/report.html" } },
  },
  "file.prepare": {
    params: { conversationId: "s1", path: "docs/report.html", asset: "img/a.png" },
    result: {
      path: "/work/app/docs/report.html",
      name: "report.html",
      kind: "html",
      mime: "text/html",
      size: 12,
      hash: "a".repeat(64),
      object: `${"a".repeat(64)}.${"b".repeat(16)}`,
      key: "A".repeat(43) + "=",
      nonce: "A".repeat(11) + "=",
      chunkBytes: 1048576,
      reused: false,
      assets: ["img/a.png"],
      project: { projectId: "p1", path: "docs/report.html" },
    },
  },
  "project.search": { params: { projectId: "p1", query: "app" }, result: { results: [{ path: "src/app.ts", name: "app.ts" }] } },
  "project.fileHighlight": { params: { job: "j1", from: 0 }, result: { palette: ["#fff"], lines: [], done: true } },
  "project.git": {
    params: { projectId: "p1" },
    result: { branch: "main", files: 2, remote: true, remoteName: "origin", upstream: true, defaultBranch: "main", ahead: 1, behind: 0, aheadOfDefault: 1, pr: { number: 5, url: "https://example.com/pr/5" } },
  },
  "project.gitAction": { params: { projectId: "p1", action: "commit", message: "fix", paths: ["a.ts"] }, result: { message: "ok" } },
  "visual.dispatch": { params: { conversationId: "s1", turnId: "t1", itemId: "r4", documentId: "d1", handler: "1:0", value: 2 }, result: { tree: { kind: "text" }, reset: false } },
  "mono.document": { params: { documentId: "d1" }, result: { id: "d1", title: "Doc" } },
  "mono.profile": { params: { monoId: "m1" }, result: { id: "m1" } },
  "mono.file": { params: { monoId: "m1", file: "soul" }, result: { text: "soul", hash: "abc" } },
  "mono.board": { params: { monoId: "m1" }, result: { items: [], open: 0, closed: 0 } },
  "mono.actionLog": {
    params: { monoId: "m1", outcome: "refused" },
    result: {
      entries: [{ seq: 1, at: 1, action: "terminals.send", class: "terminals", classLabel: "Terminals", level: "observe", levelLabel: "Observe", outcome: "refused", outcomeLabel: "Refused", what: "type into a terminal" }],
      more: false,
      classes: [{ id: "terminals", label: "Terminals" }],
      outcomes: [{ id: "refused", label: "Refused" }],
    },
  },
  "mono.boardUpdate": {
    params: { monoId: "m1", id: "t1", action: "priority", priority: "high" },
    result: {
      items: [{ id: "t1", title: "PR #1", state: "waiting", priority: "high", waitingOn: "user", needsUser: true }],
      open: 1,
      closed: 0,
    },
  },
  "mono.runAction": { params: { monoId: "m1", actionId: "qa1" }, result: { queued: true, messageId: "msg1" } },
  "mono.create": { params: {}, result: { monoId: "m2" } },
  "mono.update": { params: { monoId: "m1", name: "Ada", color: "#aabbcc", subsessions: { harness: "claude", model: "claude:opus" } }, result: null },
  "mono.saveFile": { params: { monoId: "m1", file: "memory", text: "x", expectedHash: "abc" }, result: { hash: "def" } },
  "mono.emoji": { params: { monoId: "m1", hash: "a".repeat(64) }, result: { hash: "a".repeat(64), mime: "image/png", encoding: "base64", data: "AAAA" } },
  "mono.browserApprovals": {
    params: { monoId: "m1" },
    result: {
      remoteApprovals: true,
      cards: [
        {
          id: "c1", monoId: "m1", tool: "browser_click", site: "example.com", createdMs: 1, expiresMs: 2,
          headline: "Mira wants to post", lines: ["Button: Post"], purpose: null, categories: ["post_public"],
          allowOnce: "Allow once", allowConversation: "Allow in this conversation", deny: "Don't allow",
          answerable: true, readOnlyReason: null,
        },
      ],
    },
  },
  "mono.answerBrowserApproval": { params: { monoId: "m1", approvalId: "c1", decision: "allowOnce" }, result: { ok: true } },
  "mono.reset": { params: { monoId: "m1", ticket: "t1", deleteFiles: false }, result: null },
  "mono.browserSettings": {
    params: { monoId: "m1" },
    result: {
      monoId: "m1",
      setting: { enabled: true, profileId: "default", profileName: "Personal", trust: "act", blockedOrigins: [], allowedOrigins: ["https://example.com"] },
      profiles: [{ id: "default", name: "Personal" }],
      setupAllowed: true,
      levels: [{ id: "act", label: "Act for me", explanation: "Acts" }],
      fullAutoWarning: "Text on a web page can trick a Mono into acting (prompt injection).",
    },
  },
  "mono.browserUpdate": {
    params: { monoId: "m1", enabled: true, profileId: "default", trust: "full-auto", confirmFullAuto: true, addAllowed: ["example.com"], ticket: "t1" },
    result: {
      monoId: "m1",
      setting: { enabled: true, profileId: "default", profileName: "Personal", trust: "full-auto", blockedOrigins: [], allowedOrigins: [] },
      profiles: [],
      setupAllowed: true,
      levels: [],
      fullAutoWarning: "w",
    },
  },
  "mono.delete": { params: { monoId: "m1", ticket: "t1" }, result: null },
  "chief.profile": {
    params: {},
    result: { enabled: true, name: "Chief", mascot: "owl", color: "#aabbcc", status: "idle", openCount: 1, allowWebSend: false, notifyOnDelivery: true, harness: { id: "claude", ok: true, line: "Claude Code" } },
  },
  "chief.update": {
    params: { name: "Boss", emoji: null, color: "aabbcc", model: null, notifyOnDelivery: false },
    result: { enabled: true, name: "Boss", mascot: "owl", color: "#aabbcc", status: "idle", openCount: 1, allowWebSend: false, notifyOnDelivery: false, harness: { id: "claude", ok: true, line: "Claude Code" } },
  },
  "chief.proposals": { params: {}, result: { enabled: true, proposals: [chiefProposal], openCount: 1, allowWebSend: false } },
  "host.health": {
    params: {},
    result: {
      cpuPercent: 42.5,
      memory: { usedBytes: 8_000_000_000, totalBytes: 16_000_000_000 },
      load: [1.2, 1.5, 1.7],
      highUsage: { active: false, reasons: [] },
      processes: [{ pid: 4242, name: "cargo", sessionId: "s1", cpuPercent: 180.5, memoryBytes: 900_000_000, agent: false }],
      intervalMs: 3000,
    },
  },
  "chief.machines": {
    params: {},
    result: {
      enabled: true,
      machines: [
        {
          id: "exec-1",
          name: "workstation",
          state: "connected",
          permission: "control",
          canCommand: true,
          lastSeenAgeMs: 1000,
          snapshotAgeMs: 2000,
          monos: [{ monoId: "m-build", name: "Build", status: "idle", projects: [{ id: "p1", name: "api" }], canCommand: true }],
          rows: [{ sessionId: 7, title: "Fix the parser", project: "api", branch: "main", busy: true, updatedAt: 1, owners: ["m-build"] }],
          rowsAgeMs: 3000,
          rowsCut: false,
        },
      ],
    },
  },
  "chief.proposal.send": { params: { proposalId: "p_0000abcd", expectedInstruction: "Run the tests", instruction: "Run the tests" }, result: { proposal: chiefProposal } },
  "chief.proposal.edit": { params: { proposalId: "p_0000abcd", instruction: "Run the tests" }, result: { proposal: chiefProposal } },
  "chief.proposal.cancel": { params: { proposalId: "p_0000abcd" }, result: { proposal: chiefProposal } },
  "workspace.list": {
    params: {},
    result: {
      projects: [{ id: "p1", name: "app", path: "/work/app", branch: "main", additions: 0, deletions: 0 }],
      monos: [{ id: "m1", name: "Ada", mascot: "cat", color: "#aabbcc", projectIds: ["p1"], unread: 0, status: "idle", lastMessage: "", lastActiveAt: 1 }],
      sessions: [session],
      monoSessions: [{ ...session, id: "s2", monoId: "m1", busy: true }],
      folders: [{ id: "f1", projectId: "p1", name: "Docs", sessionIds: ["s1"], collapsed: true, colorIndex: 3, customColor: "#aabbcc" }],
      monoTools: true,
      monoFiles: true,
      push: true,
      chief: { enabled: true, name: "Chief", mascot: "owl", color: "#aabbcc", status: "needs-you", openCount: 1 },
    },
  },
  "sessions.list": { params: { projectId: "p1", offset: 0, limit: 30, query: "fix", includeMonoSessions: true }, result: { sessions: [session], hasMore: false } },
  "device.leave": { params: {}, result: null },
  "device.push": { params: { token: "t" }, result: null },
  "device.enroll": { params: { invitation: "x" }, result: null },
  "device.selection": { params: {}, result: { projects: ["p1"], monos: null } },
  "device.confirm": { params: { deviceId: "dev-2", ticket: "t" }, result: {} },
  "device.deny": { params: { deviceId: "dev-2", ticket: "t" }, result: {} },
  "cloud.instances": {
    params: {},
    result: {
      instances: [{ kind: "codespace", instance: "cs-1", displayName: "cs-1", state: "available", rawState: "Available", lastUsedAt: 1, sessions: [{ sessionId: "s1", title: "Fix", busy: false }], costEstimatePerHour: 0.36, stopReport: "stopping" }],
      backends: [{ kind: "codespace", ready: true }],
      otherCount: 2,
    },
  },
  "cloud.startOptions": { params: { projectId: "p1" }, result: { backends: [{ kind: "sandbox", ready: true }], branches: ["main"], machines: [{ id: "basic", name: "Basic" }], sizes: [{ id: "small" }] } },
  "cloud.stop": { params: { sessionId: "s1" }, result: { stopped: true, warning: "1 busy session" } },
  "cloud.resume": { params: { sessionId: "s1" }, result: { accepted: true } },
  "cloud.retryStart": { params: { sessionId: "s1" }, result: {} },
  "cloud.keepRunning": { params: { sessionId: "s1" }, result: {} },
  "cloud.moveToCloud": { params: { sessionId: "s1", target: { kind: "sandbox", instance: "new", size: "small" } }, result: {} },
  "cloud.moveToLocal": { params: { sessionId: "s1" }, result: {} },
  "cloud.cancelMove": { params: { sessionId: "s1" }, result: {} },
  "desktop.updateStatus": {
    params: {},
    result: { current: "1.0.0", latest: "1.1.0", updateAvailable: true, notes: "Fixes", runningSessions: [{ id: "s1", title: "Fix bug" }], lastFailure: "Update to 1.1.0 failed: disk full" },
  },
  "terminal.open": { params: { projectId: "p1", subdir: "src/app", cols: 80, rows: 24, ticket: "tk1" }, result: { terminalId: "t1", cols: 80, rows: 24, cwd: "app/src", idleTimeoutMs: 900000, maxDurationMs: 28800000 } },
  "terminal.read": { params: { terminalId: "t1", from: 0, waitMs: 15000, maxBytes: 32768 }, result: { from: 0, next: 5, data: "aGVsbG8=", exited: null } },
  "terminal.write": { params: { terminalId: "t1", data: "bHMK" }, result: {} },
  "terminal.resize": { params: { terminalId: "t1", cols: 100, rows: 30 }, result: {} },
  "terminal.close": { params: { terminalId: "t1" }, result: {} },
  "cloudSettings.get": {
    params: {},
    result: {
      copyClaudeSetup: { enabled: false, instructions: true, noticeAccepted: false, notice: "This copies your setup." },
      github: { signedIn: true, user: "octo", codespaceScope: true },
      dockerAccounts: [{ id: "da1", dockerId: "alice", status: "valid", statusLabel: "Cloud Sandboxes access", expiresAt: null, usedBy: ["app", "sandbox box-1"] }],
      projects: [
        {
          projectId: "p1",
          name: "app",
          defaultBackend: "codespace",
          sandboxConfigured: true,
          dockerAccount: "da1",
          codespace: { baseRef: "", devcontainerPath: "", machine: null, idleTimeoutMinutes: 30 },
        },
      ],
      codespaceIdleMinutes: { min: 5, max: 240 },
    },
  },
  "cloudSettings.update": {
    params: { projectId: "p1", dockerAccount: null, codespace: { machine: "basicLinux32gb", idleTimeoutMinutes: 60 } },
    result: {
      copyClaudeSetup: { enabled: true, instructions: true, noticeAccepted: true, notice: "n" },
      github: { signedIn: false, user: null, codespaceScope: false },
      dockerAccounts: [],
      projects: [],
      codespaceIdleMinutes: { min: 5, max: 240 },
    },
  },
  "cloudSettings.removePlan": {
    params: { accountId: "da1" },
    result: { planId: "plan-1", accountId: "da1", dockerId: "alice", lines: ["The stored token of alice is deleted."], projects: ["app"], live: [{ name: "box-1", state: "running" }], unchecked: [], stale: [], checkError: null },
  },
  "cloudSettings.removeAccount": {
    params: { accountId: "da1", planId: "plan-1", deleteSandboxes: false },
    result: { outcome: "done", deleted: [], forgotten: 1, projectsReset: 1 },
  },
  "desktop.update": {
    params: { confirm: true },
    result: { status: "confirmation_required", runningSessions: [{ id: "s1", title: "Fix bug" }] },
  },
  "vault.list": {
    params: {},
    result: { entries: [{ id: "v1", name: "Staging login", origin: "https://staging.example.com", username: "tester", updatedAt: 1_700_000_000_000 }] },
  },
  "vault.add": {
    params: { name: "Staging login", value: "fake-vault-value-123", origin: "https://staging.example.com", username: "tester", note: "For the release Mono" },
    result: { added: { id: "v1", name: "Staging login", updatedAt: 1 } },
  },
  "vault.update": { params: { name: "v1", newName: "Staging", value: "fake-vault-value-456" }, result: { updated: { id: "v1", name: "Staging", updatedAt: 2 } } },
  "vault.remove": { params: { name: "Staging" }, result: { removed: { id: "v1", name: "Staging", updatedAt: 2 } } },
  "vault.reveal": { params: { name: "Staging", ticket: "t1" }, result: { value: "fake-vault-value-456" } },
  "workflows.list": {
    params: {},
    result: {
      workflows: [{ id: "w1", name: "Nightly", enabled: true, triggers: [{ id: "t", type: "schedule", label: "Daily at 02:00" }], nextRunAt: 1_700_000_000_000, lastRun: { status: "done", startedAt: 1_700_000_000_000 } }],
    },
  },
  "workflows.runs": {
    params: { workflowId: "w1" },
    result: {
      workflow: { id: "w1", name: "Nightly" },
      // A status and a field a later desktop may send are accepted as they are.
      runs: [{ id: "r1", status: "waitingForUser", caller: { kind: "manual" }, startedAt: 1, future: true, nodes: [{ nodeId: "n", status: "someNewState", sessions: ["s1"] }] }],
    },
  },
};

describe("every method has a typed entry", () => {
  it("covers exactly the METHODS table", () => {
    expect(Object.keys(fixtures).sort()).toEqual(Object.keys(METHODS).sort());
  });

  for (const { name, def } of METHOD_LIST) {
    it(`${name}: accepts a realistic fixture (class ${def.class}, ${def.transport})`, () => {
      const fixture = fixtures[name];
      expect(def.params.safeParse(fixture.params).success, JSON.stringify(def.params.safeParse(fixture.params).error?.issues)).toBe(true);
      expect(def.result.safeParse(fixture.result).success, JSON.stringify(def.result.safeParse(fixture.result).error?.issues)).toBe(true);
    });
  }

  it("uses only the agreed class and transport strings", () => {
    for (const { def } of METHOD_LIST) {
      expect(METHOD_CLASSES).toContain(def.class);
      expect(["app", "host"]).toContain(def.transport);
    }
    expect(METHOD_CLASSES).toEqual(["read", "control", "param", "denied", "unsupportedWeb", "terminal"]);
  });

  it("marks device.enroll QUIC-only and the host-answered set as host", () => {
    expect(METHODS["device.enroll"].quicOnly).toBe(true);
    const host = METHOD_LIST.filter(({ def }) => def.transport === "host").map(({ name }) => name);
    expect(host.sort()).toEqual(
      [
        "conversation.watch",
        "device.confirm",
        "device.deny",
        "device.enroll",
        "device.leave",
        "device.push",
        "device.selection",
        "sessions.list",
        "terminal.close",
        "terminal.open",
        "terminal.read",
        "terminal.resize",
        "terminal.write",
        "workspace.list",
      ].sort(),
    );
  });

  it("types every method named in the 7.1 table of architecture.md", () => {
    const doc = readText("../../docs/architecture.md");
    const section = doc.slice(doc.indexOf("### 7.1 Permission classification"), doc.indexOf("### 7.2 Grants sync"));
    const names = new Set([...section.matchAll(/`((?:[a-z]+)\.(?:[A-Za-z]+))`/g)].map((m) => m[1] as string));
    // Named in 7.1 only to say they are never exposed.
    const neverExposed = new Set(["cloud.delete", "cloud.create", "cloud.rebuild"]);
    const missing = [...names].filter((name) => !neverExposed.has(name) && !isMethodName(name));
    expect(missing).toEqual([]);
    expect(names.size).toBeGreaterThan(40);
    for (const name of neverExposed) expect(isMethodName(name)).toBe(false);
  });
});

describe("full-access is never sendable", () => {
  it("is a value the desktop may report", () => {
    expect(RuntimeModeSchema.safeParse("full-access").success).toBe(true);
    const models = METHODS["models.list"].result.safeParse(fixtures["models.list"].result);
    expect(models.success).toBe(true);
  });
  it("is rejected by session.configure and session.start params", () => {
    expect(METHODS["session.configure"].params.safeParse({ conversationId: "s1", runtimeMode: "full-access" }).success).toBe(false);
    expect(METHODS["session.start"].params.safeParse({ projectId: "p1", text: "x", runtimeMode: "full-access" }).success).toBe(false);
    for (const mode of ["supervised", "auto-accept-edits", "auto"]) {
      expect(METHODS["session.configure"].params.safeParse({ conversationId: "s1", runtimeMode: mode }).success).toBe(true);
    }
  });
});

describe("file.prepare", () => {
  const { params, result } = METHODS["file.prepare"];
  it("is a read method answered by the app", () => {
    expect(METHODS["file.prepare"].class).toBe("read");
    expect(METHODS["file.prepare"].transport).toBe("app");
  });
  it("needs a path, takes an optional conversation and asset, and limits them to 1024 chars", () => {
    expect(params.safeParse({ path: "/tmp/a.png" }).success).toBe(true);
    expect(params.safeParse({ conversationId: "s1", path: "a".repeat(1024), asset: "b".repeat(1024) }).success).toBe(true);
    expect(params.safeParse({ conversationId: "s1" }).success).toBe(false);
    expect(params.safeParse({ path: "" }).success).toBe(false);
    expect(params.safeParse({ path: "a".repeat(1025) }).success).toBe(false);
    expect(params.safeParse({ path: "a", asset: "b".repeat(1025) }).success).toBe(false);
  });
  it("answers an object named by a hash and a key id, never by a path", () => {
    const ok = { path: "/a", name: "a", kind: "text", mime: "text/plain", size: 1, hash: "a".repeat(64), object: `${"a".repeat(64)}.${"b".repeat(16)}`, key: "A".repeat(43) + "=", nonce: "A".repeat(11) + "=", chunkBytes: 1, reused: true };
    expect(result.safeParse(ok).success).toBe(true);
    expect(result.safeParse({ ...ok, object: "../etc/passwd" }).success).toBe(false);
    expect(result.safeParse({ ...ok, hash: "A".repeat(64) }).success).toBe(false);
    expect(result.safeParse({ ...ok, key: "short" }).success).toBe(false);
    expect(result.safeParse({ ...ok, kind: "video" }).success).toBe(false);
  });
});

describe("chat.mentionedFile", () => {
  const params = METHODS["chat.mentionedFile"].params;
  it("is a read method answered by the app", () => {
    expect(METHODS["chat.mentionedFile"].class).toBe("read");
    expect(METHODS["chat.mentionedFile"].transport).toBe("app");
  });
  it("limits the path and asset to 1024 chars and the offset to a non-negative integer", () => {
    expect(params.safeParse({ conversationId: "mono:m1", path: "a".repeat(1024) }).success).toBe(true);
    expect(params.safeParse({ conversationId: "s1", path: "a".repeat(1025) }).success).toBe(false);
    expect(params.safeParse({ conversationId: "s1", path: "a", asset: "b".repeat(1025) }).success).toBe(false);
    expect(params.safeParse({ conversationId: "s1", path: "a", offset: -1 }).success).toBe(false);
    expect(params.safeParse({ conversationId: "s1", path: "a", offset: 1.5 }).success).toBe(false);
    expect(params.safeParse({ path: "a" }).success).toBe(false);
  });
  it("takes an optional boolean source flag", () => {
    expect(params.safeParse({ conversationId: "s1", path: "a.html", source: true }).success).toBe(true);
    expect(params.safeParse({ conversationId: "s1", path: "a.html", source: "yes" }).success).toBe(false);
  });
  it("accepts only the five kinds and the three encodings", () => {
    const result = METHODS["chat.mentionedFile"].result;
    const base = { path: "/a", name: "a", size: 0, kind: "binary", encoding: "none", data: "", offset: 0, total: 0 };
    expect(result.safeParse(base).success).toBe(true);
    expect(result.safeParse({ ...base, kind: "video" }).success).toBe(false);
    expect(result.safeParse({ ...base, encoding: "hex" }).success).toBe(false);
  });
});

describe("terminal methods", () => {
  const names = ["terminal.open", "terminal.read", "terminal.write", "terminal.resize", "terminal.close"] as const;
  it("are class terminal on the host transport, and classify() keeps the class (control does not imply it)", () => {
    for (const name of names) {
      expect(METHODS[name].class).toBe("terminal");
      expect(METHODS[name].transport).toBe("host");
      expect(classify(name, {})).toBe("terminal");
      expect(classify(name, {}, { remoteGitPush: true, remoteCloudStart: true })).toBe("terminal");
    }
  });
  it("terminal.open validates the size, the subdir and the passkey ticket", () => {
    const open = METHODS["terminal.open"].params;
    const base = { projectId: "p", cols: 80, rows: 24, ticket: "tk" };
    expect(open.safeParse(base).success).toBe(true);
    expect(open.safeParse({ ...base, subdir: "src/app" }).success).toBe(true);
    // A ticket is required (no ticket, no shell) and has a bounded size.
    expect(open.safeParse({ projectId: "p", cols: 80, rows: 24 }).success).toBe(false);
    expect(open.safeParse({ ...base, ticket: "" }).success).toBe(false);
    expect(open.safeParse({ ...base, ticket: "x".repeat(257) }).success).toBe(false);
    for (const cols of [9, 501, 80.5]) expect(open.safeParse({ ...base, cols }).success, `cols ${cols}`).toBe(false);
    for (const rows of [1, 201, 0.5]) expect(open.safeParse({ ...base, rows }).success, `rows ${rows}`).toBe(false);
    expect(open.safeParse({ ...base, cols: 10, rows: 2 }).success).toBe(true);
    expect(open.safeParse({ ...base, cols: 500, rows: 200 }).success).toBe(true);
    expect(open.safeParse({ cols: 80, rows: 24, ticket: "tk" }).success).toBe(false);
    expect(open.safeParse({ ...base, projectId: "" }).success).toBe(false);
    expect(open.safeParse({ ...base, projectId: "p".repeat(257) }).success).toBe(false);
    expect(open.safeParse({ ...base, projectId: "p".repeat(256) }).success).toBe(true);
    for (const subdir of ["../etc", "a/../b", "a\\..\\b", "/abs", "\\abs", "C:\\x", "", "x".repeat(513)]) {
      expect(open.safeParse({ ...base, subdir }).success, subdir).toBe(false);
    }
    expect(open.safeParse({ ...base, subdir: "x".repeat(512) }).success).toBe(true);
    expect(open.safeParse({ ...base, subdir: "a..b/c" }).success).toBe(true);
  });
  it("isSafeTerminalSubdir rejects a NUL byte and a parent segment, keeps dotted names", () => {
    expect(isSafeTerminalSubdir("a\0b")).toBe(false);
    expect(isSafeTerminalSubdir("..")).toBe(false);
    expect(isSafeTerminalSubdir("./a")).toBe(true);
    expect(isSafeTerminalSubdir(".hidden/..cache")).toBe(true);
  });
  it("terminal.open answers with the opened terminal only (no challenge step)", () => {
    const result = METHODS["terminal.open"].result;
    const opened = result.parse({ terminalId: "t", cols: 80, rows: 24, cwd: "app/src", idleTimeoutMs: 900000, maxDurationMs: 28800000, future: 1 });
    expect(opened).toMatchObject({ terminalId: "t", future: 1 });
    expect(result.safeParse({ challengeId: "c", expiresInMs: 60000, codeLength: 6, attempts: 3 }).success).toBe(false);
    expect(result.safeParse({ cwd: "x" }).success).toBe(false);
  });
  it("terminal.read limits waitMs, maxBytes and from, and reports an exit", () => {
    const read = METHODS["terminal.read"].params;
    expect(read.safeParse({ terminalId: "t", from: 0 }).success).toBe(true);
    expect(read.safeParse({ terminalId: "t", from: 0, waitMs: 20000, maxBytes: 32768 }).success).toBe(true);
    expect(read.safeParse({ terminalId: "t", from: 0, waitMs: 0, maxBytes: 1 }).success).toBe(true);
    expect(read.safeParse({ terminalId: "t", from: -1 }).success).toBe(false);
    expect(read.safeParse({ terminalId: "t", from: 1.5 }).success).toBe(false);
    expect(read.safeParse({ terminalId: "t", from: 0, waitMs: 20001 }).success).toBe(false);
    expect(read.safeParse({ terminalId: "t", from: 0, maxBytes: 0 }).success).toBe(false);
    expect(read.safeParse({ terminalId: "t", from: 0, maxBytes: 32769 }).success).toBe(false);
    const result = METHODS["terminal.read"].result;
    expect(result.safeParse({ from: 0, next: 0, data: "", exited: { reason: "idle" } }).success).toBe(true);
    expect(result.safeParse({ from: 0, next: 0, data: "", exited: { reason: "exit", code: 2 } }).success).toBe(true);
    expect(result.safeParse({ from: 0, next: 0, data: "" }).success).toBe(false);
    for (const reason of TERMINAL_EXIT_REASONS) expect(result.safeParse({ from: 0, next: 0, data: "", exited: { reason } }).success).toBe(true);
  });
  it("terminal.write takes at most 8192 decoded bytes of base64 and resize validates the size", () => {
    const write = METHODS["terminal.write"].params;
    expect(write.safeParse({ terminalId: "t", data: btoa("a".repeat(8192)) }).success).toBe(true);
    expect(write.safeParse({ terminalId: "t", data: btoa("a".repeat(8193)) }).success).toBe(false);
    expect(write.safeParse({ terminalId: "t", data: "not base64!" }).success).toBe(false);
    expect(write.safeParse({ terminalId: "", data: "AA==" }).success).toBe(false);
    const resize = METHODS["terminal.resize"].params;
    expect(resize.safeParse({ terminalId: "t", cols: 80, rows: 24 }).success).toBe(true);
    expect(resize.safeParse({ terminalId: "t", cols: 9, rows: 24 }).success).toBe(false);
    expect(METHODS["terminal.close"].params.safeParse({ terminalId: "t" }).success).toBe(true);
    expect(METHODS["terminal.close"].params.safeParse({}).success).toBe(false);
  });
  it("terminal.read has a client timeout entry of at least waitMs max plus 10 s", () => {
    expect(REQUEST_TIMEOUT_BY_METHOD["terminal.read"]).toBe(TERMINAL_READ_MAX_WAIT_MS + TERMINAL_READ_TIMEOUT_SLACK_MS);
  });
});

describe("param validation", () => {
  it("limits attachments to 10 and the text to 100,000 chars", () => {
    const attachment = { name: "a.txt", mimeType: "text/plain", data: "AA==" };
    const send = METHODS["conversation.send"].params;
    expect(send.safeParse({ conversationId: "s", text: "x", attachments: Array(10).fill(attachment) }).success).toBe(true);
    expect(send.safeParse({ conversationId: "s", text: "x", attachments: Array(11).fill(attachment) }).success).toBe(false);
    expect(send.safeParse({ conversationId: "s", text: "x".repeat(100_001) }).success).toBe(false);
    expect(send.safeParse({ conversationId: "s", text: "x", attachments: [{ name: "", mimeType: "a/b", data: "" }] }).success).toBe(false);
  });
  it("accepts only the documented session.start target keys", () => {
    expect(SessionStartTargetSchema.safeParse({ kind: "codespace", instance: "new", branch: "main", machine: "basic" }).success).toBe(true);
    expect(SessionStartTargetSchema.safeParse({ kind: "sandbox", size: "small" }).success).toBe(true);
    for (const forbidden of ["kit", "template", "image", "cpus", "memory", "ttl"]) {
      expect(SessionStartTargetSchema.safeParse({ kind: "sandbox", [forbidden]: "x" }).success, forbidden).toBe(false);
    }
    expect(SessionStartTargetSchema.safeParse({ kind: "local" }).success).toBe(false);
  });
  it("session.archive takes cloud keep or stop only", () => {
    const archive = METHODS["session.archive"].params;
    expect(archive.safeParse({ conversationId: "s", cloud: "keep" }).success).toBe(true);
    expect(archive.safeParse({ conversationId: "s", cloud: "delete" }).success).toBe(false);
  });
  it("sessions.handoff is a control method that names one conversation and answers with the new one", () => {
    expect(METHODS["sessions.handoff"].class).toBe("control");
    expect(METHODS["sessions.handoff"].transport).toBe("app");
    expect(classify("sessions.handoff", { conversationId: "s" })).toBe("control");
    const handoff = METHODS["sessions.handoff"];
    expect(handoff.params.safeParse({ conversationId: "s" }).success).toBe(true);
    expect(handoff.params.safeParse({}).success).toBe(false);
    expect(handoff.params.safeParse({ conversationId: "" }).success).toBe(false);
    expect(handoff.result.safeParse({ sessionId: "s2" }).success).toBe(true);
    expect(handoff.result.safeParse({}).success).toBe(false);
  });
  it("session.configure takes the compact window as standard or full, and a card reports the context meter", () => {
    const configure = METHODS["session.configure"].params;
    expect(configure.safeParse({ conversationId: "s", compactWindow: "standard" }).success).toBe(true);
    expect(configure.safeParse({ conversationId: "s", compactWindow: "full" }).success).toBe(true);
    expect(configure.safeParse({ conversationId: "s", compactWindow: "huge" }).success).toBe(false);
    expect(configure.safeParse({ conversationId: "s", compactWindow: null }).success).toBe(false);
    expect(classify("session.configure", { conversationId: "s", compactWindow: "full" })).toBe("control");
    const metered = { ...session, contextUsed: 351_000, contextWindow: 1_000_000, contextThreshold: 400_000, compactWindow: "standard", compactWindowOverride: null };
    expect(SessionCardSchema.parse(metered)).toMatchObject({ contextUsed: 351_000, contextThreshold: 400_000, compactWindow: "standard", compactWindowOverride: null });
    expect(SessionCardSchema.safeParse({ ...metered, compactWindowOverride: "full" }).success).toBe(true);
    expect(SessionCardSchema.safeParse({ ...metered, compactWindow: "huge" }).success).toBe(false);
    // A card from an older desktop, or of a conversation it has not opened, has none of them.
    expect(SessionCardSchema.safeParse(session).success).toBe(true);
  });
  it("the folder methods are control class and validate ids and names", () => {
    for (const name of ["folder.create", "folder.rename", "folder.move", "folder.delete"] as const) {
      expect(METHODS[name].class).toBe("control");
      expect(classify(name, {})).toBe("control");
    }
    const create = METHODS["folder.create"].params;
    expect(create.safeParse({ projectId: "p", conversationIds: ["s"] }).success).toBe(true);
    expect(create.safeParse({ projectId: "p", conversationIds: [] }).success).toBe(false);
    expect(create.safeParse({ projectId: "p", conversationIds: Array.from({ length: 51 }, (_, i) => `s${i}`) }).success).toBe(false);
    expect(create.safeParse({ projectId: "p", conversationIds: ["s"], name: "  " }).success).toBe(false);
    expect(create.safeParse({ projectId: "p", conversationIds: ["s"], name: "x".repeat(101) }).success).toBe(false);
    expect(create.safeParse({ conversationIds: ["s"] }).success).toBe(false);
    const rename = METHODS["folder.rename"].params;
    expect(rename.safeParse({ projectId: "p", folderId: "f", name: "A" }).success).toBe(true);
    expect(rename.safeParse({ projectId: "p", folderId: "f", name: "" }).success).toBe(false);
    const move = METHODS["folder.move"].params;
    expect(move.safeParse({ projectId: "p", conversationId: "s", folderId: null }).success).toBe(true);
    expect(move.safeParse({ projectId: "p", conversationId: "s", folderId: "f" }).success).toBe(true);
    expect(move.safeParse({ projectId: "p", conversationId: "s" }).success).toBe(false);
    expect(METHODS["folder.delete"].params.safeParse({ projectId: "p", folderId: "" }).success).toBe(false);
  });
  it("a folder card needs a hex custom color and keeps unknown fields", () => {
    const card = { id: "f", projectId: "p", name: "N", sessionIds: ["s"] };
    expect(FolderCardSchema.safeParse(card).success).toBe(true);
    expect(FolderCardSchema.safeParse({ ...card, customColor: "red" }).success).toBe(false);
    expect(FolderCardSchema.parse({ ...card, future: 1 })).toMatchObject({ future: 1 });
    // A catalog from an older desktop has no folders.
    const { folders: _folders, ...older } = fixtures["workspace.list"].result as Record<string, unknown>;
    expect(METHODS["workspace.list"].result.safeParse(older).success).toBe(true);
  });
  it("cloud.stop takes a session or an instance", () => {
    const stop = METHODS["cloud.stop"].params;
    expect(stop.safeParse({ sessionId: "s" }).success).toBe(true);
    expect(stop.safeParse({ kind: "codespace", instance: "cs" }).success).toBe(true);
    expect(stop.safeParse({ kind: "codespace" }).success).toBe(false);
  });
  it("session.answerApproval names the request by the desktop's string id only", () => {
    const answer = METHODS["session.answerApproval"].params;
    expect(answer.safeParse({ conversationId: "s", requestId: "ap-1", decision: "allow" }).success).toBe(true);
    expect(answer.safeParse({ conversationId: "s", requestId: 3, decision: "allow" }).success).toBe(false);
    expect(answer.safeParse({ conversationId: "s", requestId: "ap-1", decision: "always" }).success).toBe(false);
  });
  it("session.answerQuestion needs a well-formed reply", () => {
    const answer = METHODS["session.answerQuestion"].params;
    expect(answer.safeParse({ conversationId: "s", requestId: 1, reply: { kind: "skipped" } }).success).toBe(true);
    expect(answer.safeParse({ conversationId: "s", requestId: 1, reply: { kind: "answered" } }).success).toBe(false);
  });
});

describe("classify (architecture.md 7.1)", () => {
  it("returns fixed classes unchanged", () => {
    expect(classify("conversation.read", { conversationId: "s" })).toBe("read");
    expect(classify("cloud.instances")).toBe("read");
    expect(classify("conversation.send", {})).toBe("control");
    expect(classify("session.answerApproval", {})).toBe("control");
    expect(classify("cloud.stop", { sessionId: "s" })).toBe("control");
    expect(classify("mono.saveFile", {})).toBe("denied");
    expect(classify("mono.reset", {})).toBe("control");
    expect(classify("mono.delete", {})).toBe("control");
    expect(classify("device.push", {})).toBe("unsupportedWeb");
    expect(classify("project.fileHighlight", {})).toBe("unsupportedWeb");
  });
  it("answers unknown for an unclassified method", () => {
    expect(classify("cloud.delete", {})).toBe("unknown");
    expect(classify("nope.nope")).toBe("unknown");
    expect(classify("toString")).toBe("unknown");
  });
  it("device.confirm and device.deny are read: any confirmed device may ask, the desktop checks the ticket and the target", () => {
    expect(classify("device.confirm", { deviceId: "d", ticket: "t" })).toBe("read");
    expect(classify("device.deny", { deviceId: "d", ticket: "t" })).toBe("read");
    expect(METHODS["device.confirm"].params.safeParse({ deviceId: "d" }).success).toBe(false);
    expect(METHODS["device.deny"].params.safeParse({ deviceId: "d", ticket: "" }).success).toBe(false);
  });
  it("accounts.usage: refresh is control", () => {
    expect(classify("accounts.usage", { provider: "claude" })).toBe("read");
    expect(classify("accounts.usage", { provider: "claude", refresh: false })).toBe("read");
    expect(classify("accounts.usage", { provider: "claude", refresh: true })).toBe("control");
  });
  it("device.selection: every param combination is read (the desktop enforces narrow vs widen and the device kind)", () => {
    expect(classify("device.selection", {})).toBe("read");
    expect(classify("device.selection", { projects: ["p1"] })).toBe("read");
    expect(classify("device.selection", { monos: [] })).toBe("read");
    expect(classify("device.selection", { projects: null, addProjects: ["r1"], addMonos: ["r2"], ticket: "t" })).toBe("read");
  });
  it("project.gitAction: stage, unstage, generate and a local commit are control", () => {
    for (const action of ["stage", "unstage", "stageAll", "unstageAll", "generate"]) {
      expect(classify("project.gitAction", { action })).toBe("control");
    }
    expect(classify("project.gitAction", { action: "commit", message: "m" })).toBe("control");
    expect(classify("project.gitAction", { action: "commit", push: false })).toBe("control");
  });
  it("project.gitAction: sync, pr and a pushing commit are denied unless remoteGitPush", () => {
    for (const params of [{ action: "sync" }, { action: "pr" }, { action: "commit", push: true }, { action: "commit", createPr: true }]) {
      expect(classify("project.gitAction", params)).toBe("denied");
      expect(classify("project.gitAction", params, { remoteGitPush: true })).toBe("control");
      expect(classify("project.gitAction", params, { remoteCloudStart: true })).toBe("denied");
    }
    expect(classify("project.gitAction", { action: "rebase" }, { remoteGitPush: true })).toBe("denied");
    expect(classify("project.gitAction", {})).toBe("denied");
  });
  it("session.start: a target needs remoteCloudStart", () => {
    const target = { kind: "codespace", instance: "new" };
    expect(classify("session.start", { projectId: "p", text: "x" })).toBe("control");
    expect(classify("session.start", { projectId: "p", text: "x", target })).toBe("denied");
    expect(classify("session.start", { projectId: "p", text: "x", target }, { remoteCloudStart: true })).toBe("control");
    expect(classify("session.start", { projectId: "p", text: "x", target }, { remoteGitPush: true })).toBe("denied");
  });
  it("full-access is denied in session.configure and session.start whatever the flags", () => {
    const flags = { remoteGitPush: true, remoteCloudStart: true };
    expect(classify("session.configure", { conversationId: "s", runtimeMode: "full-access" }, flags)).toBe("denied");
    expect(classify("session.start", { projectId: "p", text: "x", runtimeMode: "full-access" }, flags)).toBe("denied");
    expect(classify("session.configure", { conversationId: "s", runtimeMode: "auto" })).toBe("control");
  });
  it("full-access in session.configure is control only on a Mono's chat, confirmed and with a ticket", () => {
    const full = { conversationId: "mono:m1", runtimeMode: "full-access", confirmFullAccess: true, ticket: "t" };
    expect(classify("session.configure", full)).toBe("control");
    expect(METHODS["session.configure"].params.safeParse(full).success).toBe(true);
    for (const bad of [
      { ...full, conversationId: "s1" },
      { ...full, conversationId: "mono:" },
      { ...full, conversationId: "chief" },
      { ...full, confirmFullAccess: undefined },
      { ...full, ticket: undefined },
      { ...full, ticket: "" },
    ]) {
      expect(classify("session.configure", bad)).toBe("denied");
      expect(METHODS["session.configure"].params.safeParse(bad).success).toBe(false);
    }
  });
  it("cloud moves need both toggles", () => {
    for (const name of ["cloud.moveToCloud", "cloud.moveToLocal", "cloud.cancelMove"]) {
      expect(classify(name, { sessionId: "s" })).toBe("denied");
      expect(classify(name, { sessionId: "s" }, { remoteCloudStart: true })).toBe("denied");
      expect(classify(name, { sessionId: "s" }, { remoteGitPush: true })).toBe("denied");
      expect(classify(name, { sessionId: "s" }, { remoteCloudStart: true, remoteGitPush: true })).toBe("control");
    }
  });
  it("resolves every param-class method to something other than param", () => {
    for (const { name, def } of METHOD_LIST) {
      if (def.class === "param") expect(["read", "control", "denied"]).toContain(classify(name, {}));
    }
  });
});

describe("project.git remoteName", () => {
  const status = { branch: "main", files: 0, remote: true, upstream: true, defaultBranch: "main", ahead: 0, behind: 0 };
  it("is an optional string, empty when there is no remote", () => {
    const result = METHODS["project.git"].result;
    expect(result.safeParse(status).success).toBe(true);
    expect(result.safeParse({ ...status, remoteName: "origin" }).success).toBe(true);
    expect(result.safeParse({ ...status, remote: false, remoteName: "" }).success).toBe(true);
    expect(result.safeParse({ ...status, remoteName: 3 }).success).toBe(false);
  });
});

describe("mono.profile resetFiles", () => {
  const result = METHODS["mono.profile"].result;
  it("is read when well formed and reads as absent when malformed, without failing the profile", () => {
    expect(result.parse({ id: "m1", resetFiles: { label: "Claude Code", supported: true, note: "n" } }).resetFiles).toEqual({ label: "Claude Code", supported: true, note: "n" });
    const bad = result.safeParse({ id: "m1", resetFiles: { label: 3, supported: "yes" } });
    expect(bad.success).toBe(true);
    expect(bad.success && bad.data.resetFiles).toBeUndefined();
    expect(bad.success && bad.data.id).toBe("m1");
  });
});

describe("mono.update heartbeat, peer messages and account", () => {
  const params = METHODS["mono.update"].params;
  it("takes off or one of the desktop's intervals, and nothing else", () => {
    for (const minutes of [0, 15, 30, 60, 120]) expect(params.safeParse({ monoId: "m1", heartbeatMinutes: minutes }).success).toBe(true);
    for (const minutes of [1, 45, 121, -15, 15.5, "15", null]) expect(params.safeParse({ monoId: "m1", heartbeatMinutes: minutes }).success).toBe(false);
  });
  it("takes a boolean peer-message switch only", () => {
    expect(params.safeParse({ monoId: "m1", acceptPeerMessages: false }).success).toBe(true);
    for (const value of ["no", 0, null]) expect(params.safeParse({ monoId: "m1", acceptPeerMessages: value }).success).toBe(false);
  });
  it("takes an account id for the sessions it starts, bounded and never empty", () => {
    expect(params.safeParse({ monoId: "m1", subsessions: { harness: "claude", model: "m", account: "account-1" } }).success).toBe(true);
    expect(params.safeParse({ monoId: "m1", subsessions: { account: "" } }).success).toBe(false);
    expect(params.safeParse({ monoId: "m1", subsessions: { account: "x".repeat(129) } }).success).toBe(false);
    expect(params.safeParse({ monoId: "m1", subsessions: { account: 7 } }).success).toBe(false);
  });
  it("still has no key for the browser, access, paths, habits, workflows or the soul", () => {
    const keys = Object.keys(params.shape).sort();
    expect(keys).toEqual(["acceptPeerMessages", "addProject", "color", "heartbeatMinutes", "mascot", "monoId", "name", "removeProject", "subsessions"]);
  });
});

describe("mono.profile settings and browser status", () => {
  const result = METHODS["mono.profile"].result;
  const browser = {
    enabled: true,
    profile: "Work",
    trust: "act",
    trustLabel: "Act for me",
    blockedOrigins: ["https://bank.example"],
    allowedOrigins: [],
    blockedCount: 1,
    allowedCount: 0,
    activity: [{ at: 5, tool: "browser_navigate", summary: "navigate", site: "https://a.example" }],
  };
  it("reads the heartbeat, the peer switch and the browser", () => {
    const parsed = result.parse({ id: "m1", heartbeatMinutes: 60, heartbeatIntervals: [15, 30, 60, 120], acceptPeerMessages: false, browser });
    expect(parsed.heartbeatMinutes).toBe(60);
    expect(parsed.heartbeatIntervals).toEqual([15, 30, 60, 120]);
    expect(parsed.acceptPeerMessages).toBe(false);
    expect(parsed.browser).toMatchObject({ enabled: true, profile: "Work", trust: "act" });
  });
  it("reads a malformed block as absent without failing the profile, and an unknown trust level as read only", () => {
    const bad = result.parse({ id: "m1", heartbeatMinutes: "soon", acceptPeerMessages: "yes", browser: { enabled: "yes" } });
    expect(bad.heartbeatMinutes).toBeUndefined();
    expect(bad.acceptPeerMessages).toBeUndefined();
    expect(bad.browser).toBeUndefined();
    expect(result.parse({ id: "m1", browser: { ...browser, trust: "root" } }).browser?.trust).toBe("read-only");
  });
  it("has no write method for the browser other than the passkey ticket gated setup", () => {
    // `mono.browserSettings` reads and `mono.browserUpdate` writes, only with a one-time ticket (see their tests).
    const gated = ["mono.browserApprovals", "mono.browserSettings", "mono.browserUpdate"];
    expect(Object.keys(METHODS).filter((name) => /^mono\.(set)?[bB]rowser/.test(name) && !gated.includes(name))).toEqual([]);
  });
  it("reads the hard rules, and an older desktop's absence of them", () => {
    const hardRules = [{ id: "payments-ask", title: "Payments always ask.", enforced: "The browser asks before any payment." }];
    expect(result.parse({ id: "m1", hardRules, browser }).hardRules).toEqual(hardRules);
    expect(result.parse({ id: "m1", browser }).hardRules).toBeUndefined();
    expect(result.parse({ id: "m1", hardRules: "none" }).hardRules).toBeUndefined();
  });
});

describe("vault", () => {
  it("is control only, answered by the app", () => {
    for (const name of ["vault.list", "vault.add", "vault.update", "vault.remove", "vault.reveal"] as const) {
      expect(METHODS[name]).toMatchObject({ class: "control", transport: "app" });
      expect(classify(name, {})).toBe("control");
    }
  });
  it("never carries a value in a listed entry's schema keys", () => {
    const parsed = METHODS["vault.list"].result.parse({ entries: [{ id: "v1", name: "A", updatedAt: 1 }] });
    expect(Object.keys(parsed.entries[0] ?? {})).not.toContain("value");
  });
  it("checks the name, field and value limits", () => {
    const add = METHODS["vault.add"].params;
    expect(add.safeParse({ name: "A", value: "fake-vault-value-123" }).success).toBe(true);
    expect(add.safeParse({ name: "", value: "x" }).success).toBe(false);
    expect(add.safeParse({ name: "x".repeat(121), value: "x" }).success).toBe(false);
    expect(add.safeParse({ name: "A", value: "" }).success).toBe(false);
    expect(add.safeParse({ name: "A", value: "x".repeat(8192) }).success).toBe(true);
    expect(add.safeParse({ name: "A", value: "x".repeat(8193) }).success).toBe(false);
    // 8192 bytes, not characters: 2731 three-byte characters are 8193 bytes.
    expect(add.safeParse({ name: "A", value: "\u20ac".repeat(2731) }).success).toBe(false);
    expect(add.safeParse({ name: "A", value: "x", origin: "o".repeat(513) }).success).toBe(false);
    expect(add.safeParse({ name: "A", value: "x", username: "u".repeat(513) }).success).toBe(false);
    expect(add.safeParse({ name: "A", value: "x", note: "n".repeat(2001) }).success).toBe(false);
    expect(add.safeParse({ name: "A", value: "x", extra: true }).success).toBe(false);
    expect(METHODS["vault.update"].params.safeParse({ name: "A", value: "" }).success).toBe(false);
    expect(METHODS["vault.reveal"].params.safeParse({ name: "A" }).success).toBe(true);
    const many = Array.from({ length: 501 }, (_, i) => ({ id: `v${i}`, name: `n${i}`, updatedAt: 1 }));
    expect(METHODS["vault.list"].result.safeParse({ entries: many }).success).toBe(false);
  });
});

describe("chief.update", () => {
  const params = METHODS["chief.update"].params;
  it("is a control method answered by the app", () => {
    expect(METHODS["chief.update"]).toMatchObject({ class: "control", transport: "app" });
    expect(METHOD_LIST.some((entry) => entry.name === "chief.update")).toBe(true);
  });
  it("accepts each allowed field, with null resetting emoji, model and effort", () => {
    for (const ok of [{ name: " Boss " }, { mascot: "owl" }, { emoji: "x" }, { emoji: null }, { color: "#aabbcc" }, { color: "AABBCC" }, { model: null }, { effort: null }, { notifyOnDelivery: true }]) {
      expect(params.safeParse(ok).success, JSON.stringify(ok)).toBe(true);
    }
  });
  it("refuses every field that would widen the device's power, and any unknown key", () => {
    for (const key of ["enabled", "harness", "account", "allowWebSend", "soul", "memory", "anything"]) {
      expect(params.safeParse({ name: "Boss", [key]: key === "enabled" || key === "allowWebSend" ? true : "x" }).success, key).toBe(false);
      expect(params.safeParse({ [key]: true }).success, `${key} alone`).toBe(false);
    }
  });
  it("refuses an empty object, a blank or long name and a bad color", () => {
    for (const bad of [{}, { name: "   " }, { name: "x".repeat(41) }, { color: "#abc" }, { color: "#gggggg" }, { notifyOnDelivery: "yes" }]) {
      expect(params.safeParse(bad).success, JSON.stringify(bad)).toBe(false);
    }
  });
});

describe("host.health", () => {
  const result = METHODS["host.health"].result;
  const reading = { cpuPercent: null, memory: null, load: null, highUsage: { active: false, reasons: [] }, processes: [], intervalMs: 3000 };
  it("is a read over the app transport and takes no parameters", () => {
    expect(METHODS["host.health"]).toMatchObject({ class: "read", transport: "app" });
    expect(classify("host.health")).toBe("read");
    expect(METHODS["host.health"].params.safeParse({}).success).toBe(true);
  });
  it("accepts a first reading with nothing measured, keeps unknown fields and reasons", () => {
    expect(result.safeParse(reading).success).toBe(true);
    const parsed = result.parse({ ...reading, extra: 1, highUsage: { active: true, reasons: ["cpu", "future"] } });
    expect(parsed).toMatchObject({ extra: 1, highUsage: { reasons: ["cpu", "future"] } });
  });
  it("refuses a negative CPU, an empty memory total and a process without its session", () => {
    expect(result.safeParse({ ...reading, cpuPercent: -1 }).success).toBe(false);
    expect(result.safeParse({ ...reading, memory: { usedBytes: 1, totalBytes: 0 } }).success).toBe(false);
    const process = { pid: 1, name: "n", cpuPercent: 1, memoryBytes: 1, agent: false };
    expect(result.safeParse({ ...reading, processes: [process] }).success).toBe(false);
  });
});

describe("chief.machines", () => {
  const result = METHODS["chief.machines"].result;
  it("is a read over the app transport", () => {
    expect(METHODS["chief.machines"]).toMatchObject({ class: "read", transport: "app" });
    expect(METHOD_LIST.some((entry) => entry.name === "chief.machines")).toBe(true);
  });
  it("accepts the disabled answer and an empty list", () => {
    expect(result.safeParse({ enabled: false }).success).toBe(true);
    expect(result.safeParse({ enabled: true, machines: [] }).success).toBe(true);
  });
  it("keeps unknown fields and a state this client does not know", () => {
    const machine = { id: "e", name: "n", state: "future", canCommand: false, monos: [], rows: [], rowsCut: false, extra: 1 };
    const parsed = result.parse({ enabled: true, machines: [machine], more: true });
    expect(parsed.machines?.[0]).toMatchObject({ state: "future", extra: 1 });
  });
  it("refuses a machine without its flags and over-long text", () => {
    const machine = { id: "e", name: "n", state: "off", canCommand: false, monos: [], rows: [], rowsCut: false };
    expect(result.safeParse({ enabled: true, machines: [{ ...machine, rowsCut: undefined }] }).success).toBe(false);
    expect(result.safeParse({ enabled: true, machines: [{ ...machine, name: "x".repeat(513) }] }).success).toBe(false);
    expect(result.safeParse({ enabled: true, machines: [{ ...machine, permission: "owner" }] }).success).toBe(false);
  });
  it("takes no parameters", () => {
    expect(METHODS["chief.machines"].params.safeParse({}).success).toBe(true);
  });
});

describe("mono playbook", () => {
  it("reads the playbook like the soul and memory, and saving stays denied for web", () => {
    expect(METHODS["mono.file"].params.safeParse({ monoId: "m1", file: "playbook" }).success).toBe(true);
    expect(METHODS["mono.file"].params.safeParse({ monoId: "m1", file: "habits" }).success).toBe(false);
    expect(METHODS["mono.saveFile"].class).toBe("denied");
  });

  it("reports whether the nightly check is on, and ignores a malformed value", () => {
    expect(MonoProfileResultSchema.parse({ nightlyCheck: true }).nightlyCheck).toBe(true);
    expect(MonoProfileResultSchema.parse({ nightlyCheck: "yes" }).nightlyCheck).toBeUndefined();
  });
});

describe("mono actions", () => {
  it("runs one as control on the app transport, by its id", () => {
    expect(METHODS["mono.runAction"].class).toBe("control");
    expect(METHODS["mono.runAction"].transport).toBe("app");
    const params = METHODS["mono.runAction"].params;
    expect(params.safeParse({ monoId: "m1", actionId: "qa1" }).success).toBe(true);
    expect(params.safeParse({ monoId: "m1" }).success).toBe(false);
    expect(params.safeParse({ monoId: "m1", actionId: "x".repeat(65) }).success).toBe(false);
  });

  it("lists the actions in the profile, and ignores a malformed list", () => {
    const profile = MonoProfileResultSchema.parse({
      quickActions: [
        { id: "qa1", name: "Review PRs", prompt: "Review" },
        { id: "qa2", name: "Digest", prompt: "Summarize" },
      ],
    });
    expect(profile.quickActions?.map((a) => a.name)).toEqual(["Review PRs", "Digest"]);
    expect(MonoProfileResultSchema.parse({ quickActions: "nope" }).quickActions).toBeUndefined();
  });
});

describe("mono.actionLog", () => {
  it("is a read on the app transport", () => {
    expect(METHODS["mono.actionLog"].class).toBe("read");
    expect(METHODS["mono.actionLog"].transport).toBe("app");
  });

  it("takes only known outcomes and a bounded page", () => {
    const params = METHODS["mono.actionLog"].params;
    expect(params.safeParse({ monoId: "m1", class: "sessions", outcome: "done", before: 9, limit: 200 }).success).toBe(true);
    expect(params.safeParse({ monoId: "m1", outcome: "approved" }).success).toBe(false);
    expect(params.safeParse({ monoId: "m1", limit: 201 }).success).toBe(false);
    expect(params.safeParse({ monoId: "m1", before: 0 }).success).toBe(false);
    expect(params.safeParse({ class: "sessions" }).success).toBe(false);
  });
});

describe("mono.board", () => {
  it("reads as a read and changes one item as control, on the app transport", () => {
    expect(METHODS["mono.board"].class).toBe("read");
    expect(METHODS["mono.boardUpdate"].class).toBe("control");
    expect(METHODS["mono.boardUpdate"].transport).toBe("app");
  });

  it("takes only the user's five changes, a known priority and a bounded note", () => {
    const params = METHODS["mono.boardUpdate"].params;
    expect(params.safeParse({ monoId: "m1", id: "t1", action: "note", body: "x" }).success).toBe(true);
    expect(params.safeParse({ monoId: "m1", id: "t1", action: "archive" }).success).toBe(false);
    expect(params.safeParse({ monoId: "m1", id: "t1", action: "priority", priority: "urgent" }).success).toBe(false);
    expect(params.safeParse({ monoId: "m1", id: "t1", action: "note", body: "x".repeat(2001) }).success).toBe(false);
    expect(params.safeParse({ monoId: "m1", action: "done" }).success).toBe(false);
  });
});
