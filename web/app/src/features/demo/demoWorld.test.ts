import { FIXTURE_HANDLERS, MockDesktop } from "@monoptah/mock-desktop";
import { describe, expect, it } from "vitest";
import { scriptFor } from "./demoScripts";
import { DEMO_MONO, dress, dressHandlers, replySteps, scriptReplies, seedDemo } from "./demoWorld";

function makeWorld() {
  const desktop = new MockDesktop({ desktopId: "demo", name: "MacBook Pro", now: () => Date.now() });
  seedDemo(desktop);
  dressHandlers(desktop.world);
  const timers: Array<{ run: () => void; at: number }> = [];
  scriptReplies(desktop.world, { setTimeout: (run: () => void, at: number) => timers.push({ run, at }) });
  const flush = () => {
    while (timers.length) for (const t of timers.sort((a, b) => a.at - b.at).splice(0)) t.run();
  };
  return { world: desktop.world, flush, timers };
}

type AnyItem = { type: string; text?: string };
const allText = (turn: { items: unknown[] } | undefined) => ((turn?.items ?? []) as AnyItem[]).filter((i) => i.type === "text" || i.type === "notice").map((i) => i.text).join(" ");
const handler = (name: string) => (FIXTURE_HANDLERS as unknown as Record<string, (p: unknown, c: unknown) => unknown>)[name]!;

describe("the landing demo world", () => {
  it("leaves no example, fake or placeholder strings in the seeded workspace", () => {
    const { world } = makeWorld();
    const seen = JSON.stringify({ projects: world.projects(), monos: world.monos(), sessions: [...world.sessions.values()].map((s) => ({ ...world.card(s), turns: s.turns })) });
    expect(seen.replace(/"(id|monoId|projectId)":"[^"]*"/g, "")).not.toMatch(/Example|example-|Fake|\bfake (codespace|sandbox|detail|notes)|Canned|Please look at the example/);
    expect(world.card(world.session("sess-local-1")).modelName).toBe("Claude Opus 5");
  });

  it("dresses display strings of the fixture handlers but never ids", () => {
    expect(dress({ id: "example-model-1", name: "Example Model One", branch: "example-branch" })).toEqual({ id: "example-model-1", name: "Claude Opus 5", branch: "main" });
    const { world } = makeWorld();
    const models = handler("models.list")({ conversationId: "sess-demo-1" }, { world }) as { models: Array<{ name: string }>; current: { harness: string } };
    expect(models.models.map((m) => m.name)).toContain("GPT-5.5 Codex");
    expect(models.current.harness).toBe("codex");
  });

  it("answers with a reply that fits the prompt, streamed and then finished", () => {
    const { world, flush, timers } = makeWorld();
    world.send("sess-local-1", "the sync test is flaky");
    const s = world.session("sess-local-1");
    expect(s.busy).toBe(true);
    expect(timers.length).toBeGreaterThan(5);
    flush();
    expect(s.busy).toBe(false);
    expect(s.turns.at(-1)?.items.map((i) => i.type)).toEqual(["header", "work", "text"]);
    expect(allText(s.turns.at(-1))).toMatch(/20 of 20/);
    expect(scriptFor("make the page faster").answer).toMatch(/p95/);
    expect(scriptFor("yes please open the PR").answer).toMatch(/PR ready/);
    expect(scriptFor("Add a health check").answer).toMatch(/Add a health check/);
  });

  it("stops a reply on Stop", () => {
    const { world, timers } = makeWorld();
    world.send("sess-local-1", "refactor the config");
    handler("session.cancel")({ conversationId: "sess-local-1" }, { world });
    for (const t of timers.splice(0)) t.run();
    const s = world.session("sess-local-1");
    expect(s.busy).toBe(false);
    expect(allText(s.turns.at(-1))).toMatch(/Stopped/);
  });

  it("starts a new session with the picked agent and answers an approval either way", () => {
    const { world, flush } = makeWorld();
    const { sessionId } = world.startSession({ projectId: "proj-alpha", text: "Write docs for the CLI", harness: "codex", model: "gpt-5.5-codex" } as never);
    flush();
    expect(world.session(sessionId).harness).toBe("codex");
    expect(allText(world.session(sessionId).turns.at(-1))).toMatch(/docs/i);
    handler("session.answerApproval")({ conversationId: "sess-local-approval", requestId: "41", decision: "deny" }, { world });
    flush();
    const s = world.session("sess-local-approval");
    expect(s.approvals).toEqual([]);
    expect(allText(s.turns.at(-1))).toMatch(/won't run/);
  });

  it("lets a Mono delegate a session and report back with PR ready", () => {
    const { world, flush } = makeWorld();
    world.send(`mono:${DEMO_MONO}`, "Can you fix the flaky test?");
    flush();
    const turns = world.session(`mono:${DEMO_MONO}`).turns;
    expect(turns.at(-2)?.items.map((i) => i.type)).toEqual(["text", "sessions"]);
    expect(allText(turns.at(-1))).toMatch(/PR ready/);
    expect(allText(turns.at(-1))).toMatch(/“Fix the flaky test” is done/);
  });

  it("keeps a reply short", () => {
    const total = replySteps(scriptFor("x"), "claude").reduce((sum: number, step) => sum + step.wait, 0);
    expect(total).toBeLessThan(15_000);
  });
});
