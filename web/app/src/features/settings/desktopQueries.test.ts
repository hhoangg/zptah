import { QueryClient } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DesktopLinkError, type DesktopLink } from "./desktopLink";
import { busyRetryDelay, retryWhenBusy, selectionQuery } from "./desktopQueries";

describe("retryWhenBusy", () => {
  it("retries a busy answer a few times, then gives up", () => {
    const busy = new DesktopLinkError("Desktop is busy; try again", "busy");
    expect([0, 1, 2, 3].map((count) => retryWhenBusy(count, busy))).toEqual([true, true, true, true]);
    expect(retryWhenBusy(4, busy)).toBe(false);
  });

  it("never retries another failure", () => {
    expect(retryWhenBusy(0, new DesktopLinkError("The desktop is offline", "desktop_offline"))).toBe(false);
    expect(retryWhenBusy(0, new DesktopLinkError("no", "forbidden"))).toBe(false);
    expect(retryWhenBusy(0, new Error("boom"))).toBe(false);
  });

  it("backs off", () => {
    expect([0, 1, 2, 3].map(busyRetryDelay)).toEqual([500, 1000, 2000, 4000]);
  });
});

describe("a settings query on a busy desktop", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("succeeds once the desktop has room again instead of staying in error", async () => {
    const selection = { projects: null, monos: null };
    const call = vi.fn().mockRejectedValueOnce(new DesktopLinkError("Desktop is busy; try again", "busy")).mockRejectedValueOnce(new DesktopLinkError("Desktop is busy; try again", "busy")).mockResolvedValue(selection);
    const link = { call } as unknown as DesktopLink;
    const client = new QueryClient();
    const pending = client.fetchQuery(selectionQuery("d1", link));
    await vi.advanceTimersByTimeAsync(500 + 1000);
    await expect(pending).resolves.toEqual(selection);
    expect(call).toHaveBeenCalledTimes(3);
  });
});
