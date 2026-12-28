import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Turn } from "@monoptah/protocol";
import { createQueryClient } from "@/lib/queryClient";
import { catalogKey, conversationKey } from "./queries.ts";
import { emptyConversation, type ConversationState } from "./conversationState.ts";
import { ConversationWatcher, READ_POLL_MAX_MS, READ_POLL_MS, WATCH_RECOVERY_MAX, WATCH_TAIL, conversationQueryOptions, openConversation, openConversationWatchers } from "./conversation.ts";
import { forgetSends } from "./sendMemory.ts";
import { MemoryPersistAdapter, clearPersistedCache, loadPersistedSends, loadPersistedTurns, registerPersistAdapter, type PersistAdapter } from "./persist.ts";
import { FakeClient, flush, requestError } from "./testing.ts";

const text = (id: string, value: string): Turn => ({ id, items: [{ type: "text", id: `${id}:a`, text: value }] });
const user = (id: string, value: string): Turn => ({ id, items: [{ type: "user", id: `${id}:u`, text: value }] });

let client: FakeClient;
let queryClient: ReturnType<typeof createQueryClient>;
let previous: PersistAdapter;
const key = () => conversationKey("dk1", "c1");
const state = () => queryClient.getQueryData<ConversationState>(key())!;

beforeEach(() => {
  client = new FakeClient();
  queryClient = createQueryClient();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
});
afterEach(() => {
  registerPersistAdapter(previous);
});

function watcher(): ConversationWatcher {
  const w = new ConversationWatcher({ client: client.asClient(), queryClient, conversationId: "c1" });
  w.start();
  return w;
}

describe("watch", () => {
  it("registers conversation.watch with incremental and the tail, and writes frames to the conversation key", async () => {
    watcher();
    expect(client.live.registration.method).toBe("conversation.watch");
    expect(client.live.openedWith[0]).toEqual({ conversationId: "c1", tail: WATCH_TAIL, incremental: true });
    client.frame({ busy: true, older: true, order: ["a", "b"], turns: [text("a", "one"), text("b", "two")] });
    expect(state().turns.map((turn) => turn.id)).toEqual(["a", "b"]);
    expect(state()).toMatchObject({ busy: true, older: true, error: null });
    client.frame({ order: ["a", "b"], turns: [], patches: [{ id: "b", edits: [{ path: ["items", 0, "text"], from: 3, append: "!" }] }] });
    expect(JSON.stringify(state().turns[1])).toContain("two!");
  });

  it("a null apply closes the watch and reopens it with from set to the first held turn", async () => {
    watcher();
    client.frame({ order: ["a", "b"], turns: [text("a", "one"), text("b", "two")] });
    const first = client.live;
    // A patch for a turn the client never got cannot be applied.
    client.frame({ order: ["a", "b", "c"], turns: [], patches: [{ id: "c", edits: [] }] });
    await flush();
    expect(first.unregistered).toBe(true);
    expect(client.live).not.toBe(first);
    expect(client.live.openedWith[0]).toEqual({ conversationId: "c1", tail: WATCH_TAIL, incremental: true, from: "a" });
    // Late frames of the closed watch are ignored.
    first.registration.onFrame({ order: ["z"], turns: [text("z", "stale")] } as never);
    expect(state().turns.map((turn) => turn.id)).toEqual(["a", "b"]);
  });

  it("a second null in a row opens on the latest turns again (no from)", async () => {
    watcher();
    client.frame({ order: ["a"], turns: [text("a", "one")] });
    client.frame({ order: ["a", "x"], turns: [] });
    await flush();
    client.frame({ order: ["a", "x"], turns: [] });
    await flush();
    expect(client.live.openedWith[0]).toEqual({ conversationId: "c1", tail: WATCH_TAIL, incremental: true });
  });

  it("after a reconnect the connection asks reopenParams again and it carries from", () => {
    watcher();
    client.frame({ order: ["a", "b"], turns: [text("a", "one"), text("b", "two")] });
    client.reconnect();
    expect(client.live.openedWith).toHaveLength(2);
    expect(client.live.openedWith[1]).toMatchObject({ from: "a", incremental: true });
    // The reopened watch sends every turn again; unchanged turns keep their identity.
    const held = state().turns[0];
    client.frame({ order: ["a", "b", "c"], turns: [text("a", "one"), text("b", "two"), text("c", "three")] });
    expect(state().turns).toHaveLength(3);
    expect(held).toBeDefined();
  });

  it("an error from the desktop is shown until the next good frame", () => {
    watcher();
    client.live.registration.onError?.(requestError("not_found"));
    expect(state().error).toBe("not_found");
    client.frame({ order: [], turns: [] });
    expect(state().error).toBeNull();
  });

  it("shows persisted turns first, marked cachedOnly, and opens without from", async () => {
    await registerAndSeed();
    watcher();
    await flush();
    expect(state()).toMatchObject({ cachedOnly: true });
    expect(state().turns.map((turn) => turn.id)).toEqual(["p1"]);
    expect(client.live.openedWith[0]).not.toHaveProperty("from");
    client.frame({ order: ["a"], turns: [text("a", "fresh")] });
    expect(state()).toMatchObject({ cachedOnly: false });
    expect(state().turns.map((turn) => turn.id)).toEqual(["a"]);
  });

  it("stop unregisters and saves the last turns", async () => {
    const w = watcher();
    client.frame({ order: ["a"], turns: [text("a", "one")] });
    const live = client.live;
    w.stop();
    expect(live.unregistered).toBe(true);
    await flush();
    expect(await loadPersistedTurns("dk1", "c1")).toEqual([text("a", "one")]);
  });

  it("the registry shares one watcher and unregisters on the last close", () => {
    const one = openConversation(queryClient, client.asClient(), "c1");
    const two = openConversation(queryClient, client.asClient(), "c1");
    expect(one.watcher).toBe(two.watcher);
    expect(client.watches).toHaveLength(1);
    expect(openConversationWatchers(queryClient, "dk1")).toHaveLength(1);
    one.close();
    expect(client.watches[0]?.unregistered).toBe(false);
    two.close();
    expect(client.watches[0]?.unregistered).toBe(true);
    expect(openConversationWatchers(queryClient, "dk1")).toHaveLength(0);
  });
});

async function registerAndSeed(): Promise<void> {
  const { persistTurns } = await import("./persist.ts");
  await persistTurns("dk1", "c1", [text("p1", "old")]);
  expect(await loadPersistedTurns("dk1", "c1")).toHaveLength(1);
}

describe("optimistic turns", () => {
  it("inserts an optimistic user turn, then drops it when the desktop turn arrives", async () => {
    const w = watcher();
    client.frame({ order: ["a"], turns: [text("a", "hello")] });
    const sending = w.send("hi there");
    expect(state().optimistic).toMatchObject([{ id: "pending:1", text: "hi there", status: "sending", baseline: 0 }]);
    expect(await sending).toEqual({ sent: true });
    expect(state().optimistic[0]?.status).toBe("sent");
    client.frame({ order: ["a", "u1"], turns: [user("u1", "hi there")] });
    expect(state().optimistic).toEqual([]);
  });

  it("a failed send is marked not_sent and keeps the text", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("session_ended"));
    expect(await w.send("lost")).toEqual({ sent: false, error: "session_ended" });
    expect(state().optimistic).toMatchObject([{ text: "lost", status: "not_sent", error: "session_ended" }]);
  });

  it("is never re-sent after a reconnect; only retry() re-sends, with the same command id", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("session_ended"));
    await w.send("lost");
    const first = client.request.mock.calls.filter((call) => call[0] === "conversation.send");
    expect(first).toHaveLength(1);
    client.reconnect();
    client.setStatus("ready");
    await flush();
    expect(client.request.mock.calls.filter((call) => call[0] === "conversation.send")).toHaveLength(1);
    expect(state().optimistic[0]?.status).toBe("not_sent");
    expect(await w.retry("pending:1")).toEqual({ sent: true });
    const sends = client.request.mock.calls.filter((call) => call[0] === "conversation.send");
    expect(sends).toHaveLength(2);
    expect((sends[1]?.[2] as { id: string }).id).toBe((sends[0]?.[2] as { id: string }).id);
    expect(state().optimistic[0]?.status).toBe("sent");
  });

  it("the read after a reconnect reconciles a send whose reply was lost", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("session_ended"));
    await w.send("arrived anyway");
    expect(state().optimistic[0]?.status).toBe("not_sent");
    client.request.mockResolvedValueOnce({ turns: [user("u1", "arrived anyway")], older: false, busy: false });
    await w.read();
    expect(state().optimistic).toEqual([]);
  });

  it("a later message landing does not drop a turn marked not_sent (I2)", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("busy"));
    await w.send("A");
    expect(state().optimistic[0]).toMatchObject({ id: "pending:1", status: "not_sent", error: "busy" });
    expect(await w.send("B")).toEqual({ sent: true });
    client.frame({ order: ["u1"], turns: [user("u1", "B")] });
    expect(state().optimistic).toMatchObject([{ id: "pending:1", text: "A", status: "not_sent" }]);
    // A desktop message typed elsewhere does not drop it either.
    client.frame({ order: ["u1", "u2"], turns: [user("u1", "B"), user("u2", "typed on the desktop")] });
    expect(state().optimistic).toMatchObject([{ id: "pending:1", text: "A", status: "not_sent" }]);
    // The user retries it and it lands.
    expect(await w.retry("pending:1")).toEqual({ sent: true });
    client.frame({ order: ["u1", "u2", "u3"], turns: [user("u1", "B"), user("u2", "typed on the desktop"), user("u3", "A")] });
    expect(state().optimistic).toEqual([]);
  });

  it("an ambiguous not_sent turn is dropped only by a user item with its own text", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("timeout"));
    await w.send("maybe arrived");
    client.frame({ order: ["u1"], turns: [user("u1", "something else")] });
    expect(state().optimistic).toHaveLength(1);
    client.frame({ order: ["u1", "u2"], turns: [user("u1", "something else"), user("u2", "maybe arrived")] });
    expect(state().optimistic).toEqual([]);
  });

  it("stop writes nothing for a revoked desktop (L11)", async () => {
    const adapter = new MemoryPersistAdapter();
    registerPersistAdapter(adapter);
    const w = watcher();
    client.frame({ order: ["a"], turns: [text("a", "one")] });
    client.store.setState({ revoked: true });
    w.stop();
    await flush();
    expect(await loadPersistedTurns("dk1", "c1")).toBeUndefined();
  });

  it("retry only works for a not_sent turn", async () => {
    const w = watcher();
    expect(await w.retry("pending:9")).toEqual({ sent: false, error: "nothing_to_retry" });
    await w.send("ok");
    expect(await w.retry("pending:1")).toEqual({ sent: false, error: "nothing_to_retry" });
  });
});

describe("cloud and approvals", () => {
  const cloud = { kind: "codespace" as const, instance: "fake-codespace-one", state: "available" as const };
  const approval = { requestId: "41", label: "Run example command", detail: "example-cli --check (fake detail)" };

  it("keeps them from frames, leaves them when absent, and clears approvals with []", () => {
    watcher();
    client.frame({ order: [], turns: [], cloud, approvals: [approval] });
    expect(state()).toMatchObject({ cloud, approvals: [approval] });
    client.frame({ order: [], turns: [], busy: true });
    expect(state()).toMatchObject({ cloud, approvals: [approval], busy: true });
    client.frame({ approvals: [] });
    expect(state().approvals).toEqual([]);
    expect(state().cloud).toEqual(cloud);
  });

  it("takes them from conversation.read, which replaces the fields", async () => {
    const w = watcher();
    client.request.mockResolvedValueOnce({ turns: [], older: false, cloud, approvals: [approval] });
    await w.read();
    expect(state()).toMatchObject({ cloud, approvals: [approval] });
    client.request.mockResolvedValueOnce({ turns: [], older: false, cloud: null });
    await w.read();
    expect(state().cloud).toBeUndefined();
    expect(state().approvals).toEqual([]);
  });

  it("clears a cached queue on a null in a new watch, and keeps it while a frame or read leaves it out", async () => {
    const queue = {
      paused: false,
      items: [{ id: "m1", version: "v1", text: "waiting", canEdit: true, canRemove: true, canSend: true }],
    };
    queryClient.setQueryData<ConversationState>(key(), { ...emptyConversation(), queue });
    const w = watcher();
    client.frame({ order: [], turns: [] });
    expect(state().queue).toEqual(queue);
    client.request.mockResolvedValueOnce({ turns: [], older: false });
    await w.read();
    expect(state().queue).toEqual(queue);
    client.frame({ queue: null });
    expect(state().queue).toBeNull();
  });

  it("emptyConversation has no cloud and no approvals", () => {
    expect(emptyConversation()).toMatchObject({ cloud: undefined, approvals: [] });
  });
});

const sendCalls = () => client.request.mock.calls.filter((call) => call[0] === "conversation.send");

describe("wake consent (architecture.md 6.6)", () => {
  it("never sends wake unless the caller passes it, and a refused send leaves no Not sent turn behind", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("wake_required"));
    expect(await w.send("hello")).toEqual({ sent: false, error: "wake_required" });
    expect(sendCalls()[0]?.[1]).toEqual({ conversationId: "c1", text: "hello" });
    // The caller still holds the text: nothing is left in the transcript or retry list.
    expect(state().optimistic).toEqual([]);
  });

  it("sends wake: true once when the caller passes it (a new command id, as the signature differs)", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("wake_required"));
    await w.send("hello");
    expect(await w.send("hello", undefined, { wake: true })).toEqual({ sent: true });
    expect(sendCalls()).toHaveLength(2);
    expect(sendCalls()[1]?.[1]).toEqual({ conversationId: "c1", text: "hello", wake: true });
    expect((sendCalls()[1]?.[2] as { id: string }).id).not.toBe((sendCalls()[0]?.[2] as { id: string }).id);
    expect(state().optimistic).toMatchObject([{ text: "hello", status: "sent" }]);
  });

  it("a wake_required answer to a retry keeps the Not sent turn (its text lives only there); retry with wake sends it", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("session_ended"));
    await w.send("lost");
    client.request.mockRejectedValueOnce(requestError("wake_required"));
    expect(await w.retry("pending:1")).toEqual({ sent: false, error: "wake_required" });
    expect(state().optimistic).toMatchObject([{ text: "lost", status: "not_sent", error: "wake_required" }]);
    expect(await w.retry("pending:1", { wake: true })).toEqual({ sent: true });
    expect(sendCalls().map((call) => (call[1] as { wake?: true }).wake)).toEqual([undefined, undefined, true]);
  });
});

describe("Send and wake (one message, one command id)", () => {
  const ids = () => sendCalls().map((call) => (call[2] as { id: string }).id);
  const wakes = () => sendCalls().map((call) => (call[1] as { wake?: true }).wake);

  it("Try again after a lost answer repeats the same call with the same id, whatever the guard says now", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("timeout"));
    await w.send("hello", undefined, { wake: true });
    // The instance is awake by now, so the guard asks for no wake.
    expect(await w.retry("pending:1")).toEqual({ sent: true });
    expect(wakes()).toEqual([true, true]);
    expect(new Set(ids()).size).toBe(1);
  });

  it("Try again with a wake repeats a plain send first, and wakes only when nothing was sent", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("timeout"));
    await w.send("one");
    expect(await w.retry("pending:1", { wake: true })).toEqual({ sent: true });
    expect(wakes()).toEqual([undefined, undefined]);
    expect(new Set(ids()).size).toBe(1);
    client.request.mockRejectedValueOnce(requestError("timeout"));
    await w.send("two");
    client.request.mockRejectedValueOnce(requestError("wake_required"));
    expect(await w.retry("pending:2", { wake: true })).toEqual({ sent: true });
    expect(wakes().slice(2)).toEqual([undefined, undefined, true]);
  });

  it.each(["not_loaded", "wake_unfinished"])("keeps the reason %s of a dropped message, and its retry is a new send", async (reason) => {
    const w = watcher();
    await w.send("hello", undefined, { wake: true });
    client.frame({ order: [], turns: [], unsent: { commandId: ids()[0]!, at: 1, reason } });
    expect(state().optimistic).toMatchObject([{ status: "not_sent", error: reason }]);
    expect(await w.retry("pending:1")).toEqual({ sent: true });
    expect(wakes()).toEqual([true, undefined]);
  });

  it("a message dropped because the wake failed is Not sent again, and its retry is a new send", async () => {
    const w = watcher();
    await w.send("hello", undefined, { wake: true });
    expect(state().optimistic).toMatchObject([{ status: "sent" }]);
    client.frame({ order: [], turns: [], unsent: { commandId: "another-tab", at: 1 } });
    expect(state().optimistic).toMatchObject([{ status: "sent" }]);
    client.frame({ order: [], turns: [], unsent: { commandId: ids()[0]!, at: 1 } });
    expect(state().optimistic).toMatchObject([{ text: "hello", status: "not_sent", error: "wake_failed" }]);
    client.request.mockRejectedValueOnce(requestError("wake_required"));
    expect(await w.retry("pending:1")).toEqual({ sent: false, error: "wake_required" });
    expect(await w.retry("pending:1", { wake: true })).toEqual({ sent: true });
    expect(wakes()).toEqual([true, undefined, true]);
    expect(ids()[2]).not.toBe(ids()[0]);
  });

  const unsentFrame = (commandId: string) => client.frame({ order: [], turns: [], unsent: { commandId, at: 1, reason: "wake_failed" } });
  /** Lets the store work: its reads and writes run one after the other. */
  const settled = async () => {
    for (let i = 0; i < 10; i += 1) await flush();
  };
  /** A new page: only what the persist adapter holds is left. */
  const reload = () => {
    client = new FakeClient();
    queryClient = createQueryClient();
    return watcher();
  };

  it("a message dropped after the conversation was closed and opened again is Not sent, and its retry works", async () => {
    const first = openConversation(queryClient, client.asClient(), "c1");
    const files = [{ name: "a.png" }] as never;
    await first.watcher.send("hello", files, { wake: true });
    first.close();
    const second = openConversation(queryClient, client.asClient(), "c1");
    expect(second.watcher).not.toBe(first.watcher);
    unsentFrame(ids()[0]!);
    expect(state().optimistic).toMatchObject([{ text: "hello", status: "not_sent", error: "wake_failed" }]);
    expect(await second.watcher.retry(state().optimistic[0]!.id, { wake: true })).toEqual({ sent: true });
    expect(sendCalls()[1]?.[1]).toMatchObject({ text: "hello", attachments: files, wake: true });
    // The desktop repeats the old report; it says nothing about the new send.
    unsentFrame(ids()[0]!);
    await settled();
    expect(state().optimistic).toMatchObject([{ status: "sent" }]);
    expect(state().unsentNotice).toBeNull();
    // A second send in the reopened conversation is a turn of its own.
    await second.watcher.send("next");
    expect(new Set(state().optimistic.map((turn) => turn.id)).size).toBe(2);
  });

  it("a message dropped after a reload comes back as Not sent, until it was sent again", async () => {
    await watcher().send("hello", undefined, { wake: true });
    const command = ids()[0]!;
    await settled();
    reload();
    unsentFrame(command);
    await settled();
    expect(state().optimistic).toMatchObject([{ text: "hello", status: "not_sent", error: "wake_failed" }]);
    expect(state().unsentNotice).toBeNull();
    // Not dealt with: the next page shows it as well.
    const page = reload();
    unsentFrame(command);
    await settled();
    expect(await page.retry(state().optimistic[0]!.id)).toEqual({ sent: true });
    expect(sendCalls()[0]?.[1]).toEqual({ conversationId: "c1", text: "hello" });
    await settled();
    reload();
    unsentFrame(command);
    await settled();
    expect(state().optimistic).toEqual([]);
    expect(state().unsentNotice).toBeNull();
  });

  it("the same report repeated while the retry goes out changes nothing", async () => {
    const w = watcher();
    await w.send("hello", undefined, { wake: true });
    unsentFrame(ids()[0]!);
    const retry = w.retry("pending:1", { wake: true });
    // Before the store answered, and so before the call went out.
    unsentFrame(ids()[0]!);
    expect(await retry).toEqual({ sent: true });
    expect(wakes()).toEqual([true, true]);
    unsentFrame(ids()[0]!);
    await settled();
    expect(state().optimistic).toMatchObject([{ status: "sent" }]);
    // The desktop drops the new one as well.
    unsentFrame(ids()[1]!);
    expect(state().optimistic).toMatchObject([{ status: "not_sent", error: "wake_failed" }]);
  });

  it("a report that arrives before the answer of the send is asked for again after it", async () => {
    const w = watcher();
    let command = "";
    client.request.mockImplementationOnce(async (_method, _params, options) => {
      command = (options as { id: string }).id;
      unsentFrame(command);
      return {};
    });
    client.request.mockImplementationOnce(async () => ({ turns: [], older: false, unsent: { commandId: command, at: 1, reason: "wake_failed" } }));
    await w.send("hello", undefined, { wake: true });
    await settled();
    expect(state().optimistic).toMatchObject([{ text: "hello", status: "not_sent", error: "wake_failed" }]);
  });

  it("a retry that did not go out keeps the text for the next page", async () => {
    const w = watcher();
    await w.send("hello", undefined, { wake: true });
    const command = ids()[0]!;
    unsentFrame(command);
    client.request.mockRejectedValueOnce(requestError("not_ready"));
    expect(await w.retry("pending:1", { wake: true })).toEqual({ sent: false, error: "not_ready" });
    await settled();
    const page = reload();
    unsentFrame(command);
    await settled();
    expect(state().optimistic).toMatchObject([{ text: "hello", status: "not_sent" }]);
    // Refused again and then accepted: the old report is over for good.
    client.request.mockRejectedValueOnce(requestError("not_ready"));
    await page.retry(state().optimistic[0]!.id);
    expect(await page.retry(state().optimistic[0]!.id)).toEqual({ sent: true });
    unsentFrame(command);
    await settled();
    expect(state().optimistic).toMatchObject([{ status: "sent" }]);
  });

  it("a wake-send whose answer was lost is still known when a retry never left the page", async () => {
    const w = watcher();
    client.request.mockRejectedValueOnce(requestError("timeout"));
    await w.send("hello", undefined, { wake: true });
    client.request.mockRejectedValueOnce(requestError("not_ready"));
    await w.retry("pending:1");
    const command = ids()[0]!;
    await settled();
    reload();
    unsentFrame(command);
    await settled();
    expect(state().optimistic).toMatchObject([{ text: "hello", status: "not_sent", error: "wake_failed" }]);
  });

  it("the files of a message are gone after a reload: a retry says so and sends nothing", async () => {
    await watcher().send("look", [{ name: "a.png" }] as never, { wake: true });
    const command = ids()[0]!;
    await settled();
    const page = reload();
    unsentFrame(command);
    await settled();
    expect(state().optimistic).toMatchObject([{ text: "look", attachments: 1, status: "not_sent" }]);
    expect(await page.retry(state().optimistic[0]!.id)).toEqual({ sent: false, error: "attachments_lost" });
    expect(sendCalls()).toHaveLength(0);
    expect(state().optimistic).toMatchObject([{ status: "not_sent", error: "attachments_lost" }]);
  });

  it("a second tab that shows the same dropped message does not send it twice", async () => {
    await watcher().send("hello", undefined, { wake: true });
    const command = ids()[0]!;
    await settled();
    const tabs = [reload()];
    const [firstClient, firstQueries] = [client, queryClient];
    unsentFrame(command);
    await settled();
    tabs.push(reload());
    unsentFrame(command);
    await settled();
    expect(await tabs[1]!.retry(state().optimistic[0]!.id)).toEqual({ sent: true });
    await settled();
    [client, queryClient] = [firstClient, firstQueries];
    expect(await tabs[0]!.retry(state().optimistic[0]!.id)).toEqual({ sent: false, error: "nothing_to_retry" });
    expect(sendCalls()).toHaveLength(0);
    expect(state().optimistic).toEqual([]);
  });

  it("a dropped message nobody here knows shows a notice; dismissed, it stays away", async () => {
    const w = watcher();
    unsentFrame("unknown");
    await settled();
    expect(state().optimistic).toEqual([]);
    expect(state().unsentNotice).toEqual({ commandId: "unknown", code: "wake_failed" });
    w.dismissUnsent();
    expect(state().unsentNotice).toBeNull();
    unsentFrame("unknown");
    await settled();
    expect(state().unsentNotice).toBeNull();
    reload();
    unsentFrame("unknown");
    await settled();
    expect(state().unsentNotice).toBeNull();
    // The desktop takes a report back.
    unsentFrame("other");
    await settled();
    expect(state().unsentNotice).not.toBeNull();
    client.frame({ order: [], turns: [], unsent: null });
    expect(state().unsentNotice).toBeNull();
  });

  it("nothing is written for a desktop that was signed out", async () => {
    const w = watcher();
    await settled();
    const sending = w.send("hello", undefined, { wake: true });
    queryClient.removeQueries({ queryKey: ["link", "dk1"] });
    await sending;
    await settled();
    expect((await loadPersistedSends("dk1", "c1")).waking).toEqual([]);
  });

  it("a write on its way does not bring the text back after the desktop was forgotten", async () => {
    await watcher().send("hello", undefined, { wake: true });
    // The write has begun: it reads the store first.
    forgetSends(queryClient, "dk1");
    await clearPersistedCache("dk1");
    await settled();
    expect(await loadPersistedSends("dk1", "c1")).toEqual({ waking: [], settled: [] });
  });
});

describe("a session that is local again", () => {
  const cloud = { kind: "sandbox" as const, instance: "fake-sandbox-one", state: "stopped" as const };
  const card = { id: "c1", projectId: "p1", title: "T", harness: "claude", model: "m", branch: "main", updatedAt: 1, target: { kind: "sandbox", instance: "fake-sandbox-one", state: "stopped" }, cloudState: "stopped", startup: { step: "create" } };
  const seedCatalog = () => queryClient.setQueryData(catalogKey("dk1"), { projects: [], sessions: [card, { ...card, id: "other" }] });
  const cards = () => (queryClient.getQueryData(catalogKey("dk1")) as { sessions: Array<Record<string, unknown>> }).sessions;
  const clearedCard = () => {
    expect(cards().find((c) => c.id === "c1")).toMatchObject({ target: { kind: "local" } });
    expect(cards().find((c) => c.id === "c1")).not.toHaveProperty("cloudState");
    expect(cards().find((c) => c.id === "c1")).not.toHaveProperty("startup");
    // Another session's card is untouched.
    expect(cards().find((c) => c.id === "other")).toMatchObject({ cloudState: "stopped", startup: { step: "create" } });
  };

  it("a read with cloud: null clears the cloud field and the card's target, state and startup", async () => {
    const w = watcher();
    seedCatalog();
    client.frame({ order: [], turns: [], cloud });
    client.request.mockResolvedValueOnce({ turns: [], older: false, cloud: null });
    await w.read();
    expect(state().cloud).toBeUndefined();
    clearedCard();
  });

  it("a read that merely omits cloud keeps both (the desktop omits it before its cloud marks load)", async () => {
    const w = watcher();
    seedCatalog();
    client.frame({ order: [], turns: [], cloud });
    client.request.mockResolvedValueOnce({ turns: [], older: false });
    await w.read();
    expect(state().cloud).toEqual(cloud);
    expect(cards().find((c) => c.id === "c1")).toMatchObject({ target: { kind: "sandbox" }, cloudState: "stopped", startup: { step: "create" } });
  });

  it("a frame with cloud: null clears it, a frame without the field leaves it", () => {
    watcher();
    seedCatalog();
    client.frame({ order: [], turns: [], cloud });
    client.frame({ busy: true });
    expect(state().cloud).toEqual(cloud);
    expect(cards().find((c) => c.id === "c1")).toMatchObject({ cloudState: "stopped" });
    client.frame({ cloud: null } as never);
    expect(state().cloud).toBeUndefined();
    clearedCard();
  });

  it("the fallback read of conversationQueryOptions clears the card the same way, and not when cloud is omitted", async () => {
    seedCatalog();
    client.request.mockResolvedValueOnce({ turns: [], older: false });
    await queryClient.fetchQuery({ ...conversationQueryOptions("dk1", "c1", { connection: client.asClient() }), staleTime: 0 });
    expect(cards().find((c) => c.id === "c1")).toMatchObject({ cloudState: "stopped" });
    client.request.mockResolvedValueOnce({ turns: [], older: false, cloud: null });
    await queryClient.fetchQuery({ ...conversationQueryOptions("dk1", "c1", { connection: client.asClient() }), staleTime: 0 });
    clearedCard();
  });
});

describe("watch recovery after an error (F-32, mobile WorkspaceProvider.tsx:363-396)", () => {
  afterEach(() => vi.useRealTimers());
  const reads = () => client.request.mock.calls.filter((call) => call[0] === "conversation.read");

  it("reads once, waits 1 s, then opens the watch again", async () => {
    vi.useFakeTimers();
    watcher();
    client.request.mockResolvedValue({ turns: [text("a", "polled")], older: false });
    const first = client.live;
    first.registration.onError?.(requestError("busy"));
    await vi.advanceTimersByTimeAsync(0);
    expect(reads()).toHaveLength(1);
    expect(state().turns.map((turn) => turn.id)).toEqual(["a"]);
    await vi.advanceTimersByTimeAsync(READ_POLL_MS - 1);
    expect(client.watches).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(first.unregistered).toBe(true);
    expect(client.watches).toHaveLength(2);
    expect(client.live.openedWith[0]).toMatchObject({ conversationId: "c1", from: "a" });
    // No endless reading in between.
    await vi.advanceTimersByTimeAsync(READ_POLL_MS * 0.5);
    expect(reads()).toHaveLength(1);
  });

  it("backs off between reopens and gives up after WATCH_RECOVERY_MAX failures in a row", async () => {
    vi.useFakeTimers();
    watcher();
    client.request.mockResolvedValue({ turns: [], older: false });
    const waits: number[] = [];
    for (let attempt = 0; attempt < WATCH_RECOVERY_MAX; attempt += 1) {
      const count = client.watches.length;
      client.live.registration.onError?.(requestError("busy"));
      const expected = Math.min(READ_POLL_MAX_MS, READ_POLL_MS * 2 ** attempt);
      waits.push(expected);
      await vi.advanceTimersByTimeAsync(expected - 1);
      expect(client.watches).toHaveLength(count);
      await vi.advanceTimersByTimeAsync(1);
      expect(client.watches).toHaveLength(count + 1);
    }
    expect(waits.slice(0, 4)).toEqual([1_000, 2_000, 4_000, 8_000]);
    const opened = client.watches.length;
    const before = reads().length;
    client.live.registration.onError?.(requestError("busy"));
    await vi.advanceTimersByTimeAsync(READ_POLL_MAX_MS * 5);
    expect(client.watches).toHaveLength(opened);
    expect(reads()).toHaveLength(before);
  });

  it("a frame resets the backoff", async () => {
    vi.useFakeTimers();
    watcher();
    client.request.mockResolvedValue({ turns: [], older: false });
    client.live.registration.onError?.(requestError("busy"));
    await vi.advanceTimersByTimeAsync(READ_POLL_MS);
    client.frame({ order: [], turns: [] });
    const count = client.watches.length;
    client.live.registration.onError?.(requestError("busy"));
    await vi.advanceTimersByTimeAsync(READ_POLL_MS);
    expect(client.watches).toHaveLength(count + 1);
  });

  it.each(["not_found", "revoked"])("%s is permanent: no read, no reopen", async (code) => {
    vi.useFakeTimers();
    watcher();
    client.live.registration.onError?.(requestError(code));
    await vi.advanceTimersByTimeAsync(READ_POLL_MAX_MS * 3);
    expect(reads()).toHaveLength(0);
    expect(client.watches).toHaveLength(1);
    expect(state().error).toBe(code);
  });

  it("does not reopen while the link is not ready (the reconnect does) or after stop", async () => {
    vi.useFakeTimers();
    const w = watcher();
    client.request.mockResolvedValue({ turns: [], older: false });
    client.live.registration.onError?.(requestError("busy"));
    client.setStatus("reconnecting");
    await vi.advanceTimersByTimeAsync(READ_POLL_MS * 2);
    expect(client.watches).toHaveLength(1);
    client.setStatus("ready");
    client.live.registration.onError?.(requestError("busy"));
    w.stop();
    await vi.advanceTimersByTimeAsync(READ_POLL_MAX_MS);
    expect(client.watches).toHaveLength(1);
  });

  it("a dead watch is filled by one read, not a poll", async () => {
    vi.useFakeTimers();
    watcher();
    client.request.mockResolvedValue({ turns: [], older: false });
    client.live.registration.onDead?.();
    await vi.advanceTimersByTimeAsync(READ_POLL_MAX_MS * 3);
    expect(reads()).toHaveLength(1);
  });
});
