import { QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { createQueryClient } from "@/lib/queryClient";
import { useRequestControl } from "./useRequestControl";

const h = vi.hoisted(() => ({
  link: { permission: "read", requestDenied: null as { permission: "control" } | null },
  requested: null as "control" | null,
  ask: vi.fn(async () => undefined),
}));

vi.mock("@/link", () => ({ useLinkState: (select: (state: unknown) => unknown) => select(h.link) }));
vi.mock("@/features/desktops/thisDevice", () => ({ useThisDevice: () => ({ deviceId: "dev1" }) }));
vi.mock("@/features/desktops/api", () => ({
  desktopGrantsQuery: () => ({ queryKey: ["grants"], queryFn: async () => ({ grants: [{ deviceId: "dev1", requestedPermission: h.requested }] }) }),
  setRequestedPermission: h.ask,
}));

afterEach(() => {
  h.link.requestDenied = null;
  h.requested = null;
});

it("a request denied on the desktop ends the wait, and asking again waits for the next answer", async () => {
  h.requested = "control";
  const client = createQueryClient();
  const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  const { result, rerender } = renderHook(() => useRequestControl("d1"), { wrapper });
  await waitFor(() => expect(result.current.state).toBe("requested"));
  // The denial wins over a grants list that still holds the request (an old server, or a stale list).
  h.link.requestDenied = { permission: "control" };
  rerender();
  expect(result.current.state).toBe("denied");
  await act(async () => result.current.request());
  expect(h.ask).toHaveBeenCalledTimes(1);
  expect(result.current.state).toBe("requested");
  // Denied once more: a new denial, not the one the user already answered.
  h.link.requestDenied = { permission: "control" };
  rerender();
  expect(result.current.state).toBe("denied");
});
