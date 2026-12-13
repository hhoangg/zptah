import { describe, expect, it } from "vitest";
import type { SessionCard } from "@monoptah/protocol";
import { setup } from "./harness.ts";

type Client = Awaited<ReturnType<typeof setup>>["client"];

async function card(client: Client, id: string): Promise<SessionCard | undefined> {
  const catalog = await client.call("workspace.list");
  return catalog.sessions.find((s) => s.id === id);
}

describe("the context meter of a session card", () => {
  it("reports what was used, the window and where it compacts, for a session that has a meter", async () => {
    const { client } = await setup();
    expect(await card(client, "sess-local-1")).toMatchObject({
      contextUsed: 351_000,
      contextWindow: 1_000_000,
      contextThreshold: 400_000,
      compactWindow: "standard",
      compactWindowOverride: null,
    });
  });

  it("leaves the meter out of a session the desktop has not opened", async () => {
    const { client } = await setup();
    const other = await card(client, "sess-local-files");
    expect(other).toBeDefined();
    expect(other).not.toHaveProperty("contextUsed");
    expect(other).not.toHaveProperty("compactWindow");
  });

  it("session.configure moves the threshold to the full window and back", async () => {
    const { client } = await setup();
    await client.call("session.configure", { conversationId: "sess-local-1", compactWindow: "full" });
    expect(await card(client, "sess-local-1")).toMatchObject({ contextThreshold: 1_000_000, compactWindow: "full", compactWindowOverride: "full" });
    await client.call("session.configure", { conversationId: "sess-local-1", compactWindow: "standard" });
    expect(await card(client, "sess-local-1")).toMatchObject({ contextThreshold: 400_000, compactWindow: "standard", compactWindowOverride: "standard" });
  });
});

describe("sessions.handoff", () => {
  it("makes a new empty session of the same project, harness and model, and leaves the source alone", async () => {
    const { client } = await setup();
    const before = await card(client, "sess-local-1");
    const { sessionId } = await client.call("sessions.handoff", { conversationId: "sess-local-1" });
    expect(sessionId).not.toBe("sess-local-1");
    expect(await card(client, sessionId)).toMatchObject({ projectId: before?.projectId, harness: before?.harness, model: before?.model });
    expect(await card(client, "sess-local-1")).toEqual(before);
  });

  it("refuses a running turn, a cloud session and an unknown conversation", async () => {
    const { client } = await setup();
    expect(await client.request("sessions.handoff", { conversationId: "sess-local-approval" })).toMatchObject({ ok: false });
    expect(await client.request("sessions.handoff", { conversationId: "sess-codespace-1" })).toMatchObject({ ok: false, code: "unsupported_target" });
    expect(await client.request("sessions.handoff", { conversationId: "nope" })).toMatchObject({ ok: false });
  });

  it("a read-only device is refused with read_only and nothing is created", async () => {
    const { client } = await setup({ permission: "read" });
    expect(await client.request("sessions.handoff", { conversationId: "sess-local-1" })).toMatchObject({ ok: false, code: "read_only" });
    expect((await client.call("workspace.list")).sessions.some((s) => s.id.startsWith("sess-new-"))).toBe(false);
  });
});
