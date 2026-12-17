// The scripted workspace of the landing page demo (web/landing, "Not a screenshot"). It dresses the in-browser
// MockDesktop of the dev preview (sessions/dev/mockLink.ts) as a believable workspace and makes it answer: a message
// sent from the composer, a new session, an approval (allow or deny) or a Mono chat gets a scripted reply that streams
// in step by step (header, tool phases, text), as a real desktop would send it, and Stop stops it. The replies are
// picked by keywords (demoScripts.ts). Everything is local data: no account, no relay, no network, no secrets.
import { CHIEF_CONVERSATION, FIXTURE_HANDLERS, MONO_EMOJI_FIXTURE_MONO_ID, type MockDesktop } from "@monoptah/mock-desktop";
import { APPROVED, DENIED, monoScripts, scriptFor, taskTitle, type Script } from "./demoScripts";

type World = MockDesktop["world"];
type SessionRecord = NonNullable<ReturnType<World["sessions"]["get"]>>;
type MockTurn = SessionRecord["turns"][number];
type Item = Record<string, unknown> & { type: string; id: string };

export const DEMO_PROJECT = "proj-alpha";
export const DEMO_MONO = MONO_EMOJI_FIXTURE_MONO_ID;

/** The felt crew of the landing page, as Monos of the demo desktop (id suffix, name, color, job, first words). */
export const CREW = [
  { id: "tess", name: "Tess", color: "#2bb3a3", job: "Triaging new issues", hello: "Hi, I'm Tess! I triage issues every weekday at 9. Three new ones today: two bugs and a question about pricing. Want me to start a session on the empty-body bug?" },
  { id: "vio", name: "Vio", color: "#8a5cf2", job: "Reviewing PR #212", hello: "Hey, Vio here. I'm halfway through PR #212: the retry logic looks right, but one test sleeps for 5 seconds. Shall I suggest a fake timer?" },
  { id: "sunny", name: "Sunny", color: "#f5b82e", job: "Fixing the build", hello: "Sunny reporting! The build on main went red after a Node bump. I reproduced it in a sandbox and have a one-line fix ready. Open a PR?" },
  { id: "blu", name: "Blu", color: "#4f8cff", job: "Keeping the task board", hello: "Blu here. Today: 4 tasks done, 2 waiting on you, 1 blocked by CI. Want the summary as a checklist?" },
  { id: "moss", name: "Moss", color: "#39c363", job: "Watching long sessions", hello: "Moss here, with coffee. Two sessions ran overnight; both finished and their diffs are ready for review. Nothing needs you right now." },
] as const;
/** The demo Mono id of a crew name (`tess` -> `mono-tess`), or `hero` -> the main demo Mono; null if unknown. */
export function crewMonoId(name: string): string | null {
  if (name === "hero") return DEMO_MONO;
  return CREW.some((c) => c.id === name) ? `mono-${name}` : null;
}

/** The agents of the demo: harness id -> its model (id and name). */
export const MODELS: Record<string, { id: string; name: string; label: string }> = {
  claude: { id: "claude-opus-5", name: "Claude Opus 5", label: "Claude Code" },
  codex: { id: "gpt-5.5-codex", name: "GPT-5.5 Codex", label: "Codex" },
  cursor: { id: "composer-2.5", name: "Composer 2.5", label: "Cursor" },
  grok: { id: "grok-4.6", name: "Grok 4.6", label: "Grok Build" },
  opencode: { id: "opencode-kimi-k3", name: "Kimi K3", label: "OpenCode" },
};
const EXTRA_MODELS = [
  { id: "claude-sonnet-5", harness: "claude", name: "Claude Sonnet 5" },
  { id: "gpt-5.5", harness: "codex", name: "GPT-5.5" },
];
const modelName = (harness: string, model?: string) => [...Object.values(MODELS), ...EXTRA_MODELS].find((m) => m.id === model)?.name ?? MODELS[harness]?.name ?? harness;

/** Display strings of the stock fixtures -> what the demo shows instead (ids are never touched). */
const DRESS: Array<[string, string]> = [
  ["Example Model One", "Claude Opus 5"],
  ["Example Model Two", "GPT-5.5 Codex"],
  ["Example Alpha", "zptah-web"],
  ["Example Beta", "api-gateway"],
  ["Example Mono", "Hero Mono"],
  ["Example Desktop", "MacBook Pro"],
  ["Example account", "Claude Max"],
  ["Example window", "5-hour limit"],
  ["Example 2-core", "2-core, 8 GB"],
  ["Example document", "Release plan"],
  ["Example instruction", "Run the lint step before you finish"],
  ["Fake codespace one", "zptah-web codespace"],
  ["Fake codespace two", "api-gateway codespace"],
  ["Fake sandbox one", "sandbox-ci"],
  ["Fake sandbox two", "sandbox-perf"],
  ["Fake ", ""],
  ["(fake notes)", ""],
  ["(fake detail)", ""],
  ["Fixes and improvements", "Faster startup, Mono playbooks and a calmer Chief"],
  ["README.example.md", "CONTRIBUTING.md"],
  ["src/example.txt", "src/limits.ts"],
  ["src/example.ts", "src/middleware/rateLimit.ts"],
  ["example.txt", "limits.ts"],
  ["old example line", "const LIMIT = 100;"],
  ["new example line", "export const LIMIT = Number(process.env.RATE_LIMIT ?? 100);"],
  ["example notes", "review notes"],
  ["Example line of a long fixture file, filler text for paging.", "// rate limit settings"],
  ["Example file text.", "# Notes"],
  ["/example/alpha", "~/code/zptah-web"],
  ["/example/beta", "~/code/api-gateway"],
  ["/Users/example/", "~/"],
  ["example-machine", "MacBook Pro"],
  ["example-branch", "main"],
  ["example-remote", "build-box"],
  ["example-cli --check", "pnpm lint"],
  ["Run example command", "Run a shell command"],
  ["Run the example checks", "Retry failed webhooks"],
  ["Fix the example parser", "Rate-limit the public API"],
  ["Write the example report", "Write the release notes for 1.6"],
  ["Example ", ""],
  ["example ", ""],
];
/** Keys whose values are identifiers the web sends back: never dressed. */
const ID_KEY = /(^id$|Id$|Ids$|^instance$|^model$|^harness$|hash|^ref$|^token$|^kind$|^type$|^requestId$|^key$)/;

export function dress<T>(value: T, key = ""): T {
  if (typeof value === "string") {
    if (ID_KEY.test(key)) return value;
    let out: string = value;
    for (const [from, to] of DRESS) if (out.includes(from)) out = out.split(from).join(to);
    return out as T;
  }
  if (Array.isArray(value)) return value.map((v) => dress(v, key)) as T;
  if (value && typeof value === "object" && Object.getPrototypeOf(value) === Object.prototype) {
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, dress(v, k)])) as T;
  }
  return value;
}

interface Scheduler {
  setTimeout: (run: () => void, ms: number) => unknown;
}

/** One step of a scripted reply: mutates the live turn; `wait` is the pause before it in ms. */
export interface Step {
  wait: number;
  run: (turn: MockTurn, s: SessionRecord) => void;
}

const items = (turn: MockTurn) => turn.items as unknown as Item[];
const slug = (title: string) =>
  title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 28) || "task";

function doneTurns(id: string, at: number, user: string, script: Script, harness: string): MockTurn[] {
  return [
    { id: `${id}-t1`, stampAt: at - 9 * 60_000, items: [{ type: "user", id: `${id}-u1`, text: user, at: at - 9 * 60_000 }] },
    {
      id: `${id}-t2`,
      stampAt: at - 9 * 60_000,
      completedAt: at - 6 * 60_000,
      durationMs: 3 * 60_000,
      footer: true,
      copyText: script.answer,
      items: [
        { type: "header", id: `${id}-h`, live: false, durationMs: 3 * 60_000, model: modelName(harness), harness, entries: [] },
        { type: "work", id: `${id}-w`, live: false, phases: script.phases.map((p, i) => ({ id: `${id}-p${i}`, kind: p.kind, title: p.title, steps: p.steps.map((label, j) => ({ id: `${id}-p${i}s${j}`, label })) })) },
        { type: "text", id: `${id}-a1`, text: script.answer },
      ],
    } as unknown as MockTurn,
  ];
}

/** Renames the fixtures and fills every session with believable work. Call from the `seed` of `connectMockDesktop`. */
export function seedDemo(desktop: MockDesktop): void {
  const { world } = desktop;
  const at = world.now();
  const projects = world.projects() as unknown as Array<Record<string, unknown>>;
  Object.assign(projects[0]!, { name: "zptah-web", path: "~/code/zptah-web", machine: "MacBook Pro", color: "#7c5cff", defaultModel: MODELS["claude"]!.id });
  Object.assign(projects[1]!, { name: "api-gateway", path: "~/code/api-gateway", machine: "MacBook Pro", color: "#e0894a", defaultModel: MODELS["claude"]!.id });
  projects.push({ id: "proj-gamma", name: "mobile-app", path: "~/code/mobile-app", machine: "build-box (SSH)", branch: "main", color: "#2bb673", busy: true, defaultHarness: "codex", defaultModel: MODELS["codex"]!.id });
  const monos = world.monos() as unknown as Array<Record<string, unknown>>;
  Object.assign(monos[0]!, { name: "Hero Mono", mascot: "robot", color: "#e2447a", unread: 1, status: "idle", lastActiveAt: at - 4 * 60_000, lastMessage: "Triaged 6 new issues. 2 need you." });
  for (const c of CREW) monos.push({ id: `mono-${c.id}`, name: c.name, mascot: "robot", color: c.color, projectIds: ["proj-alpha"], unread: 0, status: "idle", lastActiveAt: at - 10 * 60_000, lastMessage: c.hello.split(". ")[0] });
  monos.push({ id: "mono-reviewer", name: "Reviewer", mascot: "robot", color: "#4f8cff", projectIds: ["proj-alpha", "proj-beta"], unread: 0, status: "working", lastActiveAt: at - 60_000, lastMessage: "Reviewing PR #212" });

  // Fixtures for other screens the demo does not need.
  for (const id of ["sess-mermaid-types", "sess-visual-controls", "sess-local-files", "sess-sandbox-stopped"]) world.sessions.delete(id);

  const plan: Record<string, { title: string; harness: string; branch: string; ask: string }> = {
    "sess-local-1": { title: "Rate-limit the public API", harness: "claude", branch: "feat/rate-limit", ask: "Add a token-bucket rate limit to the public API, 100 requests a minute per key. Tests too." },
    "sess-codespace-1": { title: "Upgrade to React 19 in a Codespace", harness: "cursor", branch: "chore/react-19", ask: "Upgrade the app to React 19 and fix whatever breaks." },
    "sess-codespace-starting": { title: "Profile cold start in a Docker Sandbox", harness: "grok", branch: "perf/cold-start", ask: "Profile the cold start, it feels slow." },
    "sess-remote-1": { title: "Fix the iOS build on build-box", harness: "opencode", branch: "fix/ios-build", ask: "The iOS build fails on build-box since the Xcode update. Fix it." },
  };
  for (const [id, p] of Object.entries(plan)) {
    const s = world.sessions.get(id);
    if (!s) continue;
    Object.assign(s, { title: p.title, harness: p.harness, model: MODELS[p.harness]!.id, branch: p.branch });
    s.turns = doneTurns(id, at, p.ask, scriptFor(p.ask), p.harness);
  }
  const rate = world.sessions.get("sess-local-1");
  if (rate) {
    rate.turns = doneTurns("sess-local-1", at, plan["sess-local-1"]!.ask, {
      phases: [
        { kind: "research", title: "Read 4 files", steps: ["src/middleware/index.ts", "src/config/limits.ts", "src/util/clock.ts", "test/helpers.ts"] },
        { kind: "edit", title: "Edited 3 files", steps: ["src/middleware/rateLimit.ts", "src/config/limits.ts", "test/rateLimit.test.ts"] },
        { kind: "run", title: "Ran the tests", steps: ["pnpm vitest run test/rateLimit.test.ts", "6 passed"] },
      ],
      answer: "Done. `take()` in **src/middleware/rateLimit.ts** keeps one bucket per API key and refills it from the clock.\n\n- 100 requests a minute per key, configurable in `src/config/limits.ts`\n- a `429` carries `Retry-After`\n- 6 new tests in `test/rateLimit.test.ts`, all green\n\nThe diff is **+106 -1** on `feat/rate-limit`. Want me to open the PR?",
    }, "claude");
  }

  const approval = world.sessions.get("sess-local-approval");
  if (approval) {
    Object.assign(approval, { title: "Retry failed webhooks", branch: "eng-482-webhook-retries", harness: "codex", model: MODELS["codex"]!.id, script: [] });
    approval.approvals = [{ requestId: "41", label: "Run a shell command", detail: "pnpm test --filter webhooks" }];
    approval.turns = [
      { id: "sess-local-approval-t1", stampAt: at - 120_000, items: [{ type: "user", id: "sess-local-approval-u1", text: "ENG-482: webhooks that fail should retry with backoff instead of being dropped.", at: at - 120_000 }] },
      {
        id: "sess-local-approval-t2",
        stampAt: at - 110_000,
        items: [
          { type: "header", id: "sess-local-approval-h", live: true, startedAt: at - 110_000, model: MODELS["codex"]!.name, harness: "codex", waiting: "approval", entries: [] },
          { type: "work", id: "sess-local-approval-w", live: true, phases: [{ id: "a-p1", kind: "research", title: "Read 3 files", steps: [{ id: "a-s1", label: "src/queue/retry.ts" }, { id: "a-s2", label: "src/webhooks/dispatcher.ts" }, { id: "a-s3", label: "test/retry.test.ts" }] }, { id: "a-p2", kind: "edit", title: "Edited 2 files", steps: [{ id: "a-s4", label: "src/queue/retry.ts" }, { id: "a-s5", label: "src/webhooks/dispatcher.ts" }] }] },
          { type: "text", id: "sess-local-approval-a1", text: "Retries now back off exponentially with jitter. I want to run the webhook tests next: allow it below." },
        ],
      } as unknown as MockTurn,
    ];
  }

  const visuals = world.sessions.get("sess-visuals");
  if (visuals) {
    const chart = (visuals.turns.flatMap((t) => t.items as unknown as Item[]).find((i) => i.type === "visual" && i.id.endsWith("-v3")) ?? null) as Item | null;
    Object.assign(visuals, { title: "Chart the p95 latency", harness: "claude", model: MODELS["claude"]!.id, branch: "main" });
    visuals.turns = [
      { id: "vis-t1", stampAt: at - 40 * 60_000, items: [{ type: "user", id: "vis-u1", text: "Chart the API p95 latency for this week.", at: at - 40 * 60_000 }] },
      {
        id: "vis-t2",
        stampAt: at - 40 * 60_000,
        completedAt: at - 39 * 60_000,
        durationMs: 60_000,
        footer: true,
        items: [
          { type: "header", id: "vis-h", live: false, durationMs: 60_000, model: MODELS["claude"]!.name, harness: "claude", entries: [] },
          { type: "work", id: "vis-w", live: false, phases: [{ id: "vis-p", kind: "run", title: "Queried the metrics", steps: [{ id: "vis-s", label: "metrics query api.latency.p95 --since 7d" }] }] },
          { type: "text", id: "vis-a", text: "p95 dropped from **412 ms** to **96 ms** on Thursday, when the batched sessions query shipped." },
          ...(chart
            ? [
                {
                  ...chart,
                  title: "API p95 latency",
                  tree: {
                    kind: "column",
                    gap: 8,
                    children: [
                      { kind: "stat", label: "p95 latency", value: "96 ms", detail: "-77% vs Monday", color: "accent", delta: null, trend: [420, 405, 412, 96, 94], lower_is_better: true },
                      { kind: "chart", chart_type: "bar", series: [{ label: "p95 (ms)", values: [420, 405, 412, 96, 94] }], labels: ["Mon", "Tue", "Wed", "Thu", "Fri"], height: 160 },
                    ],
                  },
                },
              ]
            : []),
        ],
      } as unknown as MockTurn,
    ];
  }

  const folder = world.folders.find((f) => f.id === "folder-parser");
  if (folder) folder.name = "API hardening";

  const more: Array<[string, string, string, string]> = [
    ["Write the release notes for 1.6", "claude", "docs/release-1.6", "Write the release notes for 1.6 from the merged PRs."],
    ["Fix the flaky sync test", "codex", "fix/sync-retry", "The sync test is flaky on CI, fix it."],
    ["Add dark mode to the settings page", "cursor", "feat/settings-dark", "Add dark mode to the settings page."],
    ["Investigate the memory leak in the worker", "grok", "perf/worker-leak", "The worker's memory keeps growing, investigate the leak."],
    ["Document the plugin API", "opencode", "docs/plugin-api", "Document the plugin API in docs/."],
    ["Paginate the sessions endpoint", "claude", "feat/paginate", "Paginate the sessions endpoint, it is slow with many rows."],
  ];
  const base = world.sessions.get("sess-local-1");
  more.forEach(([title, harness, branch, ask], i) => {
    if (!base) return;
    const id = `sess-demo-${i}`;
    const when = at - (i + 1) * 23 * 60_000;
    world.sessions.set(id, {
      ...base,
      id,
      title,
      harness,
      model: MODELS[harness]!.id,
      branch,
      projectId: i % 3 === 2 ? "proj-beta" : "proj-alpha",
      updatedAt: when,
      busy: false,
      turns: doneTurns(id, when, ask, scriptFor(ask), harness),
      approvals: [],
      script: [],
    });
  });
  const remote = world.sessions.get("sess-remote-1");
  if (remote) {
    remote.target = { kind: "remote", instance: "build-box" };
    if (remote.cloud) remote.cloud.instance = "build-box";
  }
  // Every session the fixtures still hold gets a branch and model of its own (no "example" leftovers).
  for (const s of world.sessions.values()) {
    if (s.branch === "example-branch") s.branch = s.id.startsWith("mono:") || s.id === CHIEF_CONVERSATION ? "main" : `task/${slug(s.title)}`;
    if (!MODELS[s.harness] || s.model.startsWith("example")) s.model = MODELS[s.harness]?.id ?? MODELS["claude"]!.id;
  }

  // The Mono chat: a short history with a delegated session.
  const mono = world.sessions.get(`mono:${DEMO_MONO}`);
  if (mono) {
    mono.title = "Hero Mono";
    mono.turns = [
      { id: "mono-t1", stampAt: at - 30 * 60_000, items: [{ type: "user", id: "mono-u1", text: "Morning! Anything new in the tracker?", at: at - 30 * 60_000 }] },
      {
        id: "mono-t2",
        stampAt: at - 29 * 60_000,
        completedAt: at - 28 * 60_000,
        durationMs: 60_000,
        items: [
          { type: "text", id: "mono-a1", text: "Morning! Six new issues since yesterday. I took the webhook one myself and started a session with a goal: **retries with backoff, tests green**. Two need you: a pricing question and a flaky test on `main`." },
          { type: "sessions", id: "mono-s1", sessions: [{ id: "sess-local-approval", projectId: "proj-alpha", project: "zptah-web", title: "Retry failed webhooks", harness: "codex", state: "input" }] },
        ],
      } as unknown as MockTurn,
    ];
  }
  // Each crew Mono has a chat of its own (a copy of the main Mono chat record with its own greeting).
  if (mono) {
    for (const c of CREW) {
      const id = `mono:mono-${c.id}`;
      world.sessions.set(id, {
        ...mono,
        id,
        title: c.name,
        turns: [{ id: `${c.id}-t1`, stampAt: at - 9 * 60_000, completedAt: at - 9 * 60_000, durationMs: 4_000, items: [{ type: "text", id: `${c.id}-a1`, text: c.hello }] } as unknown as MockTurn],
      } as SessionRecord);
    }
  }
  const chief = world.sessions.get(CHIEF_CONVERSATION);
  if (chief) chief.turns = [];
  for (const p of world.chief.proposals) Object.assign(p, dress({ project: p.project, sessionTitle: p.sessionTitle, instruction: p.instruction, branch: p.branch }));
  for (const p of world.chief.proposals) if (p.route.type === "viaMono") Object.assign(p.route, { monoName: "Hero Mono" });

  // The card's model name follows the session's model (the fixture card always says "Example Model One").
  const card = world.card.bind(world);
  world.card = (s) => ({ ...card(s), modelName: modelName(s.harness, s.model) });
}

/** The fixture handlers the demo answers differently: a real model menu that switches, and dressed display strings. */
export function dressHandlers(world: World): void {
  const table = FIXTURE_HANDLERS as unknown as Record<string, (p: unknown, ctx: unknown) => unknown>;
  for (const [name, handler] of Object.entries(table)) {
    if ((handler as { dressed?: boolean }).dressed) continue;
    const wrapped = (p: unknown, ctx: unknown) => {
      const result = handler(p, ctx);
      return result instanceof Promise ? result.then((r) => dress(r)) : dress(result);
    };
    (wrapped as { dressed?: boolean }).dressed = true;
    table[name] = wrapped;
  }
  table["models.list"] = (p) => {
    const id = (p as { conversationId?: string }).conversationId;
    const s = id ? world.sessions.get(id) : undefined;
    const harness = s && MODELS[s.harness] ? s.harness : "claude";
    return {
      harnesses: Object.entries(MODELS).map(([k, m]) => ({ id: k, label: m.label })),
      models: [...Object.entries(MODELS).map(([k, m]) => ({ id: m.id, harness: k, name: m.name, provider: k, settings: [] })), ...EXTRA_MODELS.map((m) => ({ ...m, provider: m.harness, settings: [] }))],
      runtimeModes: [
        { id: "supervised", label: "Supervised", hint: "Ask before each action" },
        { id: "auto-accept-edits", label: "Auto-accept edits", hint: "Accept file edits" },
        { id: "auto", label: "Auto", hint: "Run without asking" },
      ],
      accounts: [
        { id: "acct-claude", provider: "claude", label: "Claude Max", isDefault: true },
        { id: "acct-codex", provider: "codex", label: "ChatGPT Pro", isDefault: true },
      ],
      selectedAccounts: { claude: "acct-claude", codex: "acct-codex" },
      current: { harness, model: s?.model ?? MODELS[harness]!.id, modelSettings: {}, runtimeMode: "supervised" },
    };
  };
  table["accounts.usage"] = (p) => {
    const codex = (p as { provider?: string }).provider === "codex";
    const meter = (title: string, used: number, reset: string) => ({ title, usedPercent: used, percent: used, label: `${used}% used`, reset });
    return {
      accounts: {
        [codex ? "acct-codex" : "acct-claude"]: { status: { tone: "ok", label: "Active" }, updatedAt: Date.now(), stale: false, meters: codex ? [meter("5-hour limit", 31, "in 2 hours"), meter("Weekly limit", 18, "in 4 days")] : [meter("5-hour limit", 12, "in 3 hours"), meter("Weekly limit", 40, "in 2 days")] },
      },
    };
  };
  const configure = table["session.configure"]!;
  table["session.configure"] = (p, ctx) => {
    const params = p as { conversationId: string; harness?: string; model?: string };
    const s = world.sessions.get(params.conversationId);
    if (s && params.harness) s.harness = params.harness;
    if (s && params.model) s.model = params.model;
    if (s) notify(world, s.id);
    return configure(p, ctx);
  };
}

function notify(world: World, id: string): boolean {
  const s = world.sessions.get(id);
  if (!s) return false;
  s.script.unshift(() => undefined);
  return world.advance(id);
}

/** Steps for a reply: header, tool phases filling in one by one, then streamed text. */
export function replySteps(script: Script, harness: string, model?: string): Step[] {
  const steps: Step[] = [{ wait: 300, run: (turn) => void items(turn).push({ type: "header", id: `${turn.id}-h`, live: true, startedAt: Date.now(), model: modelName(harness, model), harness, entries: [] }) }];
  script.phases.forEach((p, i) => {
    steps.push({
      wait: i === 0 ? 500 : 650,
      run: (turn) => {
        let work = items(turn).find((it) => it.type === "work") as (Item & { phases: unknown[] }) | undefined;
        if (!work) {
          work = { type: "work", id: `${turn.id}-w`, live: true, phases: [] };
          items(turn).push(work);
        }
        work.phases.push({ id: `${turn.id}-p${i}`, kind: p.kind, title: p.title, steps: [] });
      },
    });
    p.steps.forEach((label, j) =>
      steps.push({
        wait: 350,
        run: (turn) => {
          const work = items(turn).find((it) => it.type === "work") as (Item & { phases: Array<{ steps: unknown[] }> }) | undefined;
          work?.phases[work.phases.length - 1]?.steps.push({ id: `${turn.id}-p${i}s${j}`, label });
        },
      }),
    );
  });
  steps.push(...streamText(script.answer));
  return steps;
}

function streamText(answer: string, id = "a"): Step[] {
  const words = answer.split(/(?<= )/);
  const out: Step[] = [];
  for (let n = 3; n < words.length + 3; n += 3) {
    const part = words.slice(0, n).join("");
    out.push({
      wait: n === 3 ? 450 : 80,
      run: (turn) => {
        const list = items(turn);
        const text = list.find((it) => it.type === "text" && it.id === `${turn.id}-${id}`);
        if (text) text.text = part;
        else list.push({ type: "text", id: `${turn.id}-${id}`, text: part, streaming: true });
      },
    });
  }
  return out;
}

/** The reply in flight per conversation, so Stop (`session.cancel`) can end it. */
const running = new Map<string, { stop: () => void }>();

/** Runs `steps` on a new live turn of `sessionId`, notifying watchers after each one (through `world.advance`). */
export function playReply(world: World, sessionId: string, steps: Step[], timers: Scheduler = window, done?: () => void): void {
  const s = world.sessions.get(sessionId);
  if (!s) return;
  running.get(sessionId)?.stop();
  const started = Date.now();
  const turn = { id: `${sessionId}-live-${started}-${Math.random().toString(36).slice(2, 6)}`, stampAt: started, items: [] } as unknown as MockTurn;
  let stopped = false;
  const push = (run: () => void) => {
    if (stopped) return;
    s.script.unshift(run);
    world.advance(sessionId);
  };
  const finish = (note?: string) => {
    for (const it of items(turn)) {
      if ("live" in it) it.live = false;
      if ("streaming" in it) delete it.streaming;
      if (it.type === "header") it.durationMs = Date.now() - started;
    }
    if (note) items(turn).push({ type: "notice", id: `${turn.id}-n`, text: note });
    Object.assign(turn, { completedAt: Date.now(), durationMs: Date.now() - started, footer: true });
    s.busy = false;
    delete s.waiting;
    running.delete(sessionId);
  };
  running.set(sessionId, {
    stop: () => {
      push(() => finish("Stopped."));
      stopped = true;
    },
  });
  push(() => {
    s.busy = true;
    s.turns.push(turn);
  });
  let at = 0;
  for (const step of steps) {
    at += step.wait;
    timers.setTimeout(() => push(() => step.run(turn, s)), at);
  }
  timers.setTimeout(() => {
    if (stopped) return;
    push(() => finish());
    stopped = true;
    done?.();
  }, at + 300);
}

/** Makes the world answer: sends, new sessions, approvals and Stop get scripted, streamed behaviour. */
export function scriptReplies(world: World, timers: Scheduler = window): void {
  const send = world.send.bind(world);
  const start = world.startSession.bind(world);
  const approve = world.answerApproval.bind(world);
  const dropCanned = (s: SessionRecord) => {
    const last = s.turns.at(-1);
    if (last && (last.items as unknown as Item[]).some((it) => it.type === "text" && it.text === "Canned reply from the mock desktop.")) s.turns.pop();
  };
  const isMono = (id: string) => id.startsWith("mono:") || id === CHIEF_CONVERSATION;

  const monoReply = (conversationId: string, text: string) => {
    const { ack, report } = monoScripts(text);
    const mono = world.session(conversationId);
    const { sessionId } = start({ projectId: DEMO_PROJECT, text });
    const delegated = world.session(sessionId);
    dropCanned(delegated);
    Object.assign(delegated, { title: taskTitle(text), harness: "claude", model: MODELS["claude"]!.id, branch: `task/${slug(text)}` });
    const sessionsItem = (state: string) => ({ type: "sessions", id: "", sessions: [{ id: sessionId, projectId: DEMO_PROJECT, project: "zptah-web", title: delegated.title, harness: "claude", state }] });
    const steps: Step[] = [...streamText(ack), { wait: 400, run: (turn) => void items(turn).push({ ...sessionsItem("working"), id: `${turn.id}-s` }) }];
    playReply(world, conversationId, steps, timers);
    // The delegated session works on its own; when it is done the Mono reports back in its chat.
    playReply(world, sessionId, replySteps(scriptFor(text), "claude"), timers, () => {
      playReply(world, conversationId, [...streamText(report), { wait: 300, run: (turn) => void items(turn).push({ ...sessionsItem("done"), id: `${turn.id}-s` }) }], timers);
      mono.updatedAt = Date.now();
    });
  };

  world.send = (conversationId, text, wake) => {
    const result = send(conversationId, text, wake);
    const s = world.session(conversationId);
    if (s.pendingSend !== null) return result;
    dropCanned(s);
    if (isMono(conversationId)) monoReply(conversationId, text);
    else playReply(world, conversationId, replySteps(scriptFor(text), s.harness, s.model), timers);
    return result;
  };
  world.startSession = (params) => {
    const result = start(params);
    const s = world.session(result.sessionId);
    const p = params as typeof params & { harness?: string; model?: string };
    if (p.harness && MODELS[p.harness]) s.harness = p.harness;
    s.model = p.model ?? MODELS[s.harness]?.id ?? MODELS["claude"]!.id;
    s.branch = `task/${slug(params.text)}`;
    if (s.pendingSend === null) {
      dropCanned(s);
      playReply(world, s.id, replySteps(scriptFor(params.text), s.harness, s.model), timers);
    }
    return result;
  };
  world.answerApproval = (conversationId, requestId, decision: "allow" | "deny" = "allow") => {
    approve(conversationId, requestId);
    const s = world.session(conversationId);
    // The waiting turn of the seed carries on: its header stops waiting, then the run continues in a new turn.
    for (const turn of s.turns)
      for (const it of turn.items as unknown as Item[]) {
        if (it.type === "header" && it.waiting) delete it.waiting;
        if ("live" in it) it.live = false;
      }
    playReply(world, conversationId, replySteps(decision === "deny" ? DENIED : APPROVED, s.harness, s.model), timers);
  };
  const table = FIXTURE_HANDLERS as unknown as Record<string, (p: unknown, ctx: unknown) => unknown>;
  table["session.answerApproval"] = (p) => {
    const params = p as { conversationId: string; requestId: string; decision: "allow" | "deny" };
    (world.answerApproval as (c: string, r: string, d: "allow" | "deny") => void)(params.conversationId, params.requestId, params.decision);
    return { sessionId: params.conversationId };
  };
  table["session.cancel"] = (p) => {
    const id = (p as { conversationId: string }).conversationId;
    const live = running.get(id);
    if (live) live.stop();
    else world.session(id).busy = false;
    return { sessionId: id };
  };
}
