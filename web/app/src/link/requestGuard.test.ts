// @vitest-environment node
import { describe, expect, it, vi } from "vitest";
import { RequestGuard } from "./requestGuard.ts";
import { LinkRequestError } from "./session.ts";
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
