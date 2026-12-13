// @vitest-environment node
import { describe, expect, it, vi } from "vitest";
import { MAX_CACHE_ENTRIES_PER_METHOD, RequestGuard } from "./requestGuard.ts";
import { LinkRequestError, type RequestOptions } from "./session.ts";
import { BROWSER_APPROVAL_MAX_BACKOFF_MS, BROWSER_APPROVAL_POLL_MS, browserApprovalPollMs } from "@/features/approvals/BrowserApprovalCard.tsx";

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("RequestGuard", () => {
  it("dedupes identical in-flight reads", async () => {
    const d = deferred<unknown>();
    const send = vi.fn(() => d.promise);
    const guard = new RequestGuard(send);
    const a = guard.request("mono.profile", { monoId: "a", x: 1 }, {});
    const b = guard.request("mono.profile", { x: 1, monoId: "a" }, {});
    d.resolve({ ok: 1 });
    await expect(Promise.all([a, b])).resolves.toEqual([{ ok: 1 }, { ok: 1 }]);
    expect(send).toHaveBeenCalledTimes(1);
  });

  it("serves models.list from the cache until the TTL or a write", async () => {
    let t = 0;
    const send = vi.fn(async () => ({ n: send.mock.calls.length }));
    const guard = new RequestGuard(send, { now: () => t });
    await guard.request("models.list", {}, {});
    await guard.request("models.list", {}, {});
    expect(send).toHaveBeenCalledTimes(1);
    await guard.request("models.update", { a: 1 }, {});
    await guard.request("models.list", {}, {});
    expect(send).toHaveBeenCalledTimes(3);
    t = 61_000;
    await guard.request("models.list", {}, {});
    expect(send).toHaveBeenCalledTimes(4);
  });

  it("clear() drops the cache", async () => {
    const send = vi.fn(async () => 1);
    const guard = new RequestGuard(send);
    await guard.request("commands.list", {}, {});
    guard.clear();
    await guard.request("commands.list", {}, {});
    expect(send).toHaveBeenCalledTimes(2);
  });

  it("limits concurrent guarded reads and does not overlap polls of one key", async () => {
    const ds = [deferred<unknown>(), deferred<unknown>(), deferred<unknown>()];
    let i = 0;
    const send = vi.fn(() => ds[i++]!.promise);
    const guard = new RequestGuard(send, { maxConcurrent: 2 });
    const p = ["a", "b", "c"].map((hash) => guard.request("mono.emoji", { monoId: "m", hash }, {}));
    await Promise.resolve();
    await Promise.resolve();
    expect(send).toHaveBeenCalledTimes(2);
    ds[0]!.resolve(1);
    await p[0];
    await Promise.resolve();
    expect(send).toHaveBeenCalledTimes(3);
    ds[1]!.resolve(1);
    ds[2]!.resolve(1);
    await Promise.all(p);
    // a second poll while the first is pending shares it
    const d = deferred<unknown>();
    const poll = vi.fn(() => d.promise);
    const g2 = new RequestGuard(poll);
    void g2.request("mono.browserApprovals", { monoId: "m" }, {});
    void g2.request("mono.browserApprovals", { monoId: "m" }, {});
    await Promise.resolve();
    expect(poll).toHaveBeenCalledTimes(1);
    d.resolve({});
  });

  it("backs off after busy without sending", async () => {
    let t = 0;
    const send = vi.fn(async () => {
      throw new LinkRequestError("Desktop is busy", "busy", 5);
    });
    const guard = new RequestGuard(send, { now: () => t });
    await expect(guard.request("models.list", {}, {})).rejects.toMatchObject({ code: "busy" });
    t = 1_000;
    await expect(guard.request("models.list", {}, {})).rejects.toMatchObject({ code: "busy", retryAfter: 4 });
    expect(send).toHaveBeenCalledTimes(1);
    t = 5_001;
    await expect(guard.request("models.list", {}, {})).rejects.toMatchObject({ code: "busy" });
    expect(send).toHaveBeenCalledTimes(2);
  });

  it("does not guard writes", async () => {
    const send = vi.fn(async () => 1);
    const guard = new RequestGuard(send);
    await guard.request("conversation.send", { a: 1 }, {});
    await guard.request("conversation.send", { a: 1 }, {});
    expect(send).toHaveBeenCalledTimes(2);
  });
});

describe("RequestGuard review fixes", () => {
  it("session.configure drops models.list and a fresh read skips the cache", async () => {
    const send = vi.fn(async () => ({}));
    const guard = new RequestGuard(send);
    await guard.request("models.list", {}, {});
    await guard.request("session.configure", { a: 1 }, {});
    await guard.request("models.list", {}, {});
    expect(send).toHaveBeenCalledTimes(3);
    await guard.request("models.list", {}, {});
    expect(send).toHaveBeenCalledTimes(3);
    await guard.request("models.list", {}, { fresh: true });
    expect(send).toHaveBeenCalledTimes(4);
  });

  it("busy on one method does not block another, and the cooldown is capped at 10 s", async () => {
    let t = 0;
    const send = vi.fn(async (method: string) => {
      if (method === "models.list") throw new LinkRequestError("busy", "busy", 60);
      return 1;
    });
    const guard = new RequestGuard(send, { now: () => t });
    await expect(guard.request("models.list", {}, {})).rejects.toMatchObject({ code: "busy" });
    await expect(guard.request("commands.list", {}, {})).resolves.toBe(1);
    t = 10_001;
    await expect(guard.request("models.list", {}, {})).rejects.toMatchObject({ code: "busy" });
    expect(send).toHaveBeenCalledTimes(3);
  });

  it("a queued read re-checks the cooldown when it gets its slot", async () => {
    const first = deferred<unknown>();
    const send = vi.fn((method: string) => (method === "models.list" && send.mock.calls.length === 1 ? first.promise : Promise.resolve(1)));
    const guard = new RequestGuard(send, { maxConcurrent: 1 });
    const a = guard.request("models.list", { n: 1 }, {});
    const b = guard.request("models.list", { n: 2 }, {});
    await Promise.resolve();
    first.reject(new LinkRequestError("busy", "busy", 5));
    await expect(a).rejects.toMatchObject({ code: "busy" });
    await expect(b).rejects.toMatchObject({ code: "busy" });
    expect(send).toHaveBeenCalledTimes(1);
  });

  it("mono.answerBrowserApproval keeps cached emoji, mono.update drops them", async () => {
    const send = vi.fn(async () => 1);
    const guard = new RequestGuard(send);
    await guard.request("mono.emoji", { monoId: "m", hash: "h" }, {});
    await guard.request("mono.answerBrowserApproval", {}, {});
    await guard.request("mono.emoji", { monoId: "m", hash: "h" }, {});
    expect(send).toHaveBeenCalledTimes(2);
    await guard.request("mono.update", {}, {});
    await guard.request("mono.emoji", { monoId: "m", hash: "h" }, {});
    expect(send).toHaveBeenCalledTimes(4);
  });

  it("a read aborted while queued is never sent", async () => {
    const hold = deferred<unknown>();
    const send = vi.fn(() => hold.promise);
    const guard = new RequestGuard(send, { maxConcurrent: 1 });
    void guard.request("mono.emoji", { monoId: "m", hash: "a" }, {});
    const ctl = new AbortController();
    const queued = guard.request("mono.emoji", { monoId: "m", hash: "b" }, { signal: ctl.signal });
    await Promise.resolve();
    ctl.abort();
    await expect(queued).rejects.toMatchObject({ code: "aborted" });
    hold.resolve(1);
    await new Promise((r) => setTimeout(r, 0));
    expect(send).toHaveBeenCalledTimes(1);
  });
});

describe("browserApprovalPollMs", () => {
  it("polls at the base interval, backs off on error, honors retryAfter, and caps", () => {
    expect(browserApprovalPollMs(null, 0)).toBe(BROWSER_APPROVAL_POLL_MS);
    expect(browserApprovalPollMs(new Error("x"), 1)).toBe(6000);
    expect(browserApprovalPollMs(new Error("x"), 2)).toBe(12000);
    expect(browserApprovalPollMs(new LinkRequestError("busy", "busy", 20), 1)).toBe(20000);
    expect(browserApprovalPollMs(new Error("x"), 99)).toBe(BROWSER_APPROVAL_MAX_BACKOFF_MS);
  });
});

/** A `send` that answers from a list of deferred values and rejects with `aborted` when its signal fires, like the session. */
function abortableSend() {
  const calls: Array<{ method: string; params: unknown; options: RequestOptions; reply: ReturnType<typeof deferred<unknown>> }> = [];
  const send = vi.fn((method: string, params: unknown, options: RequestOptions) => {
    const reply = deferred<unknown>();
    calls.push({ method, params, options, reply });
    options.signal?.addEventListener("abort", () => reply.reject(new LinkRequestError("The request was aborted", "aborted")), { once: true });
    return reply.promise;
  });
  return { send, calls };
}

const flush = async () => {
  for (let i = 0; i < 5; i += 1) await Promise.resolve();
};

describe("RequestGuard abort and invalidation", () => {
  it("an aborted read that was not sent yet is not joined by the refetch that follows", async () => {
    const { send, calls } = abortableSend();
    const guard = new RequestGuard(send);
    const ctl = new AbortController();
    const old = guard.request("mono.profile", { monoId: "m" }, { signal: ctl.signal });
    ctl.abort();
    const refetch = guard.request("mono.profile", { monoId: "m" }, { fresh: true });
    await expect(old).rejects.toMatchObject({ code: "aborted" });
    await flush();
    expect(calls.at(-1)!.options.signal?.aborted).toBe(false);
    calls.at(-1)!.reply.resolve({ ok: 2 });
    await expect(refetch).resolves.toEqual({ ok: 2 });
  });

  it("an aborted read already sent is not joined by the refetch that follows", async () => {
    const { send, calls } = abortableSend();
    const guard = new RequestGuard(send);
    const ctl = new AbortController();
    const old = guard.request("mono.profile", { monoId: "m" }, { signal: ctl.signal });
    await flush();
    expect(send).toHaveBeenCalledTimes(1);
    ctl.abort();
    const refetch = guard.request("mono.profile", { monoId: "m" }, { fresh: true });
    await expect(old).rejects.toMatchObject({ code: "aborted" });
    await flush();
    expect(send).toHaveBeenCalledTimes(2);
    calls[1]!.reply.resolve({ ok: 2 });
    await expect(refetch).resolves.toEqual({ ok: 2 });
  });

  it("the abort reaches the transport and frees the slot, but only when the last caller leaves", async () => {
    const { send, calls } = abortableSend();
    const guard = new RequestGuard(send, { maxConcurrent: 1 });
    const a = new AbortController();
    const b = new AbortController();
    const first = guard.request("mono.emoji", { monoId: "m", hash: "a" }, { signal: a.signal });
    const second = guard.request("mono.emoji", { monoId: "m", hash: "a" }, { signal: b.signal });
    const next = guard.request("mono.emoji", { monoId: "m", hash: "b" }, {});
    await flush();
    expect(send).toHaveBeenCalledTimes(1);
    a.abort();
    await expect(first).rejects.toMatchObject({ code: "aborted" });
    expect(calls[0]!.options.signal?.aborted).toBe(false);
    b.abort();
    await expect(second).rejects.toMatchObject({ code: "aborted" });
    expect(calls[0]!.options.signal?.aborted).toBe(true);
    await flush();
    // The slot is free again: the read that waited behind it went out.
    expect(send).toHaveBeenCalledTimes(2);
    calls[1]!.reply.resolve(1);
    await expect(next).resolves.toBe(1);
  });

  it("a write sent while a read is in flight keeps that read out of the cache and out of the next request", async () => {
    const { send, calls } = abortableSend();
    const guard = new RequestGuard(send);
    const read = guard.request("models.list", {}, {});
    await flush();
    const write = guard.request("session.configure", { a: 1 }, {});
    await flush();
    // Started after the write was sent: it must not share the read that began before.
    const after = guard.request("models.list", {}, {});
    await flush();
    expect(calls.map((c) => c.method)).toEqual(["models.list", "session.configure", "models.list"]);
    calls[0]!.reply.resolve({ models: "old" });
    await expect(read).resolves.toEqual({ models: "old" });
    calls[1]!.reply.resolve({});
    await write;
    calls[2]!.reply.resolve({ models: "new" });
    await expect(after).resolves.toEqual({ models: "new" });
    // Neither answer was cached: the first began before the write, the second while it ran.
    const later = guard.request("models.list", {}, {});
    await flush();
    expect(send).toHaveBeenCalledTimes(4);
    calls[3]!.reply.resolve({ models: "latest" });
    await expect(later).resolves.toEqual({ models: "latest" });
  });

  it("a read that was in flight when a write finished does not fill the cache", async () => {
    const { send, calls } = abortableSend();
    const guard = new RequestGuard(send);
    const read = guard.request("commands.list", {}, {});
    await flush();
    const write = guard.request("commands.run", { a: 1 }, {});
    await flush();
    calls[1]!.reply.resolve({});
    await write;
    calls[0]!.reply.resolve({ commands: "old" });
    await read;
    const again = guard.request("commands.list", {}, {});
    await flush();
    expect(send).toHaveBeenCalledTimes(3);
    calls[2]!.reply.resolve({ commands: "new" });
    await expect(again).resolves.toEqual({ commands: "new" });
  });

  it("reads the guard does not cover never clear a cache; a real write and a usage refresh do", async () => {
    const send = vi.fn(async () => ({}));
    const guard = new RequestGuard(send);
    await guard.request("models.list", {}, {});
    await guard.request("commands.list", {}, {});
    for (const method of ["conversation.read", "conversation.older", "project.files", "project.search", "project.changes", "accounts.usage", "cloud.instances", "visual.dispatch"]) {
      await guard.request(method, {}, {});
    }
    expect(send).toHaveBeenCalledTimes(2 + 8);
    await guard.request("models.list", {}, {});
    await guard.request("commands.list", {}, {});
    expect(send).toHaveBeenCalledTimes(10);
    await guard.request("accounts.usage", { refresh: true }, {});
    await guard.request("models.list", {}, {});
    expect(send).toHaveBeenCalledTimes(12);
    await guard.request("commands.list", {}, {});
    expect(send).toHaveBeenCalledTimes(12);
    await guard.request("session.cancel", { conversationId: "c" }, {});
    await guard.request("commands.list", {}, {});
    expect(send).toHaveBeenCalledTimes(14);
  });
});

describe("RequestGuard busy cooldown, priority and cache bound", () => {
  it("a fresh read is sent during the cooldown, and its answer ends the cooldown", async () => {
    const t = 0;
    let busy = true;
    const send = vi.fn(async () => {
      if (busy) throw new LinkRequestError("Desktop is busy", "busy", 5);
      return { ok: 1 };
    });
    const guard = new RequestGuard(send, { now: () => t });
    await expect(guard.request("models.list", {}, {})).rejects.toMatchObject({ code: "busy" });
    await expect(guard.request("models.list", {}, {})).rejects.toMatchObject({ code: "busy" });
    expect(send).toHaveBeenCalledTimes(1);
    busy = false;
    await expect(guard.request("models.list", {}, { fresh: true })).resolves.toEqual({ ok: 1 });
    expect(send).toHaveBeenCalledTimes(2);
    // Answered, so the next plain read is not refused locally (it is served from the cache the fresh read filled).
    await expect(guard.request("models.list", {}, {})).resolves.toEqual({ ok: 1 });
    await expect(guard.request("commands.list", {}, {})).resolves.toEqual({ ok: 1 });
  });

  it("an approval poll does not wait behind a full queue but is still deduped", async () => {
    const { send, calls } = abortableSend();
    const guard = new RequestGuard(send, { maxConcurrent: 2 });
    void guard.request("mono.emoji", { monoId: "m", hash: "a" }, {});
    void guard.request("mono.emoji", { monoId: "m", hash: "b" }, {});
    void guard.request("mono.emoji", { monoId: "m", hash: "c" }, {});
    const poll = guard.request("mono.browserApprovals", { monoId: "m" }, {});
    void guard.request("mono.browserApprovals", { monoId: "m" }, {});
    await flush();
    expect(calls.map((c) => c.method).sort()).toEqual(["mono.browserApprovals", "mono.emoji", "mono.emoji"]);
    calls.find((c) => c.method === "mono.browserApprovals")!.reply.resolve({ cards: [] });
    await expect(poll).resolves.toEqual({ cards: [] });
  });

  it("keeps at most MAX_CACHE_ENTRIES_PER_METHOD answers per method, least recently used first", async () => {
    const send = vi.fn(async () => 1);
    const guard = new RequestGuard(send);
    const emoji = (n: number) => guard.request("mono.emoji", { monoId: "m", hash: `h${n}` }, {});
    for (let n = 0; n < MAX_CACHE_ENTRIES_PER_METHOD; n += 1) await emoji(n);
    expect(guard.cacheSize).toBe(MAX_CACHE_ENTRIES_PER_METHOD);
    await emoji(0); // a hit: now the most recently used
    expect(send).toHaveBeenCalledTimes(MAX_CACHE_ENTRIES_PER_METHOD);
    await emoji(MAX_CACHE_ENTRIES_PER_METHOD);
    expect(guard.cacheSize).toBe(MAX_CACHE_ENTRIES_PER_METHOD);
    await emoji(0);
    expect(send).toHaveBeenCalledTimes(MAX_CACHE_ENTRIES_PER_METHOD + 1);
    await emoji(1); // the oldest left
    expect(send).toHaveBeenCalledTimes(MAX_CACHE_ENTRIES_PER_METHOD + 2);
  });

  it("drops expired answers when it stores a new one", async () => {
    let t = 0;
    const send = vi.fn(async () => 1);
    const guard = new RequestGuard(send, { now: () => t });
    for (const hash of ["a", "b", "c"]) await guard.request("mono.emoji", { monoId: "m", hash }, {});
    expect(guard.cacheSize).toBe(3);
    t = 25 * 60 * 60_000;
    await guard.request("mono.emoji", { monoId: "m", hash: "d" }, {});
    expect(guard.cacheSize).toBe(1);
  });
});
