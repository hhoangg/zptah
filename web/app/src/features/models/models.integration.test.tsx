// ModelControls, the debounced session.configure, the usage actions and the U-07 default-model row, over a
// mocked data layer (no link): the requests are checked on the mutation mocks.
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import type * as DataModule from "@/data";
import type * as LinkModule from "@/link";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageLimit } from "@monoptah/protocol";
import { SessionConfigureParamsSchema } from "@monoptah/protocol";
import { makeCatalog } from "./fixtures";

// `session.configure` goes through `mutateAsync`; `mutate` records those calls, and `configureResult` is what the desktop answers.
const mutate = vi.fn();
let configureResult: (recorded: unknown) => Promise<unknown> = () => Promise.resolve({});
const mutateAsync = vi.fn(async () => ({}));
const queryState: { data: unknown; isError: boolean; isPending: boolean; error: null; refetch: () => void } = { data: undefined, isError: false, isPending: false, error: null, refetch: () => refetch() };
const queryParams: Array<[string, unknown]> = [];
const linkStatus: { value: string } = { value: "ready" };
const refetch = vi.fn();

vi.mock("@/data", async (importOriginal) => ({
  ...(await importOriginal<typeof DataModule>()),
  useLinkQuery: (method: string, params: unknown) => {
    queryParams.push([method, params]);
    return method === "models.list" ? queryState : { data: { accounts: {} }, isError: false, isPending: false, error: null };
  },
  useLinkMutation: (method: string) => ({ mutate: (params: unknown, options?: unknown) => mutate(method, params, options), mutateAsync: (params: unknown) => (method === "session.configure" ? configureResult(mutate(method, params, undefined)) : (mutateAsync as (m: string, p: unknown) => Promise<unknown>)(method, params)), isPending: false, error: null }),
}));
vi.mock("@/link", async (importOriginal) => ({
  ...(await importOriginal<typeof LinkModule>()),
  LinkProvider: ({ children }: { children: ReactNode }) => children,
  useLinkDesktopId: () => "dk1",
  useLinkState: (selector: (state: { status: string }) => unknown) => selector({ status: linkStatus.value }),
}));

import { getPersistAdapter, MemoryPersistAdapter, registerPersistAdapter } from "@/data";
import { clearSlots, getSlot } from "@/ui/slots";
import { startingSelection, loadDefaultModels, parseDefaultModels, saveDefaultModels, EMPTY_DEFAULTS } from "./defaultModel";
import { DefaultModelSection } from "./DefaultModelSection";
import { CONFIGURE_DEBOUNCE_MS, SAVED_NOTICE_MS, useSessionConfigure, useUsageLimitActions } from "./hooks";
import { ModelControls } from "./ModelControls";
import { currentSelection } from "./modelSettings";

beforeAll(() => {
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => {};
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});

beforeEach(() => {
  mutate.mockClear();
  mutateAsync.mockClear();
  configureResult = () => Promise.resolve({});
  refetch.mockClear();
  linkStatus.value = "ready";
  queryParams.length = 0;
  queryState.data = makeCatalog();
  queryState.isError = false;
  registerPersistAdapter(new MemoryPersistAdapter());
});

const wrap = ({ children }: { children: ReactNode }) => <QueryClientProvider client={new QueryClient()}>{children}</QueryClientProvider>;

describe("ModelControls", () => {
  it("scopes models.list by session or project, and shows model, effort and access", () => {
    render(<ModelControls conversationId="c1" projectId="p1" />, { wrapper: wrap });
    expect(queryParams[0]).toEqual(["models.list", { conversationId: "c1", projectId: "p1" }]);
    expect(screen.getByRole("button", { name: "Model: Opus, Medium" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Access: Supervised" })).toBeTruthy();
  });

  it("loading and failure show a disabled placeholder", () => {
    queryState.data = undefined;
    const { rerender } = render(<ModelControls />, { wrapper: wrap });
    expect(screen.getByRole("button", { name: "Model" })).toHaveProperty("disabled", true);
    queryState.isError = true;
    rerender(<ModelControls />);
    expect(screen.getByRole("button", { name: "Models unavailable" })).toBeTruthy();
  });

  it("a new chat reports selections to the page and sends nothing", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<ModelControls projectId="p1" onChange={onChange} />, { wrapper: wrap });
    await user.click(screen.getByRole("button", { name: "Access: Supervised" }));
    await user.click(within(await screen.findByRole("menu")).getAllByRole("menuitemradio")[2]!);
    expect(onChange).toHaveBeenCalledWith(expect.objectContaining({ model: "opus", runtimeMode: "auto" }));
    expect(screen.getByRole("button", { name: "Access: Auto" })).toBeTruthy();
    expect(mutate).not.toHaveBeenCalled();
  });

  it("a running session debounces changes into one session.configure without full-access", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
      queryState.data = makeCatalog("full-access");
      render(<ModelControls conversationId="c1" />, { wrapper: wrap });
      expect(screen.getByRole("button", { name: "Access: Full access" })).toBeTruthy();
      await user.click(screen.getByRole("button", { name: "Model: Opus, Medium" }));
      await user.click(await screen.findByRole("button", { name: /Sonnet/ }));
      expect(mutate).not.toHaveBeenCalled();
      await act(async () => {
        vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS + 10);
      });
      expect(mutate).toHaveBeenCalledTimes(1);
      const [method, params] = mutate.mock.calls[0]!;
      expect(method).toBe("session.configure");
      expect(params).toMatchObject({ conversationId: "c1", harness: "claude", model: "sonnet" });
      expect("runtimeMode" in (params as object)).toBe(false);
      expect(JSON.stringify(params)).not.toContain("full-access");
      expect(SessionConfigureParamsSchema.safeParse(params).success).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("ModelControls account intent", () => {
  const flush = async () => {
    await act(async () => {
      vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS + 10);
    });
  };
  const sent = () => mutate.mock.calls.map((call) => call[1] as Record<string, unknown>);

  it("a setting change never resends the cached account, even a stale one", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
      // The snapshot says "work"; the desktop may have moved the chat to another account since.
      const catalog = makeCatalog();
      queryState.data = { ...catalog, current: { ...catalog.current, providerAccountId: "work" } };
      render(<ModelControls conversationId="mono:m1" />, { wrapper: wrap });
      await user.click(screen.getByRole("button", { name: "Access: Supervised" }));
      await user.click(within(await screen.findByRole("menu")).getAllByRole("menuitemradio")[2]!);
      await flush();
      expect(sent()).toHaveLength(1);
      expect(sent()[0]).toMatchObject({ conversationId: "mono:m1", runtimeMode: "auto" });
      expect("providerAccountId" in sent()[0]!).toBe(false);
      expect("switchAccount" in sent()[0]!).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("after a provider switch the old provider's account is neither shown nor sent", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
      const catalog = makeCatalog();
      queryState.data = { ...catalog, current: { ...catalog.current, providerAccountId: "work" } };
      render(<ModelControls conversationId="mono:m1" />, { wrapper: wrap });
      await user.click(screen.getByRole("button", { name: "Model: Opus, Medium" }));
      await user.click(await screen.findByRole("button", { name: /Codex/ }));
      await user.click(screen.getByRole("button", { name: /GPT-5/ }));
      await user.keyboard("{Escape}");
      await user.click(screen.getByRole("button", { name: /^Access:/ }));
      await user.click(within(await screen.findByRole("menu")).getAllByRole("menuitemradio")[2]!);
      await flush();
      const last = sent().at(-1)!;
      expect(last).toMatchObject({ harness: "codex", model: "gpt-5", runtimeMode: "auto" });
      expect(JSON.stringify(sent())).not.toContain("work");
    } finally {
      vi.useRealTimers();
    }
  });

  it("an account pick (a Mono, no onSwitchAccount) asks for the switch", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
      render(<ModelControls conversationId="mono:m1" />, { wrapper: wrap });
      await user.click(screen.getByRole("button", { name: "Model: Opus, Medium" }));
      await user.click(await screen.findByRole("button", { name: /^Account:/ }));
      await user.click(screen.getByRole("radio", { name: "Work" }));
      await flush();
      expect(sent().at(-1)).toMatchObject({ conversationId: "mono:m1", providerAccountId: "work", switchAccount: true });
      expect(SessionConfigureParamsSchema.safeParse(sent().at(-1)).success).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("useSessionConfigure", () => {
  it("keeps an account pick through a later change in the same debounce, and refreshes the catalog", async () => {
    vi.useFakeTimers();
    try {
      const client = new QueryClient();
      const invalidate = vi.spyOn(client, "invalidateQueries");
      const { result } = renderHook(() => useSessionConfigure("c1"), {
        wrapper: ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>,
      });
      const base = { harness: "claude", model: "opus", modelSettings: { effort: "low" }, providerAccountId: "work" };
      act(() => {
        result.current.configure(base, { switchAccount: true });
        result.current.configure({ ...base, modelSettings: { effort: "high" } });
        vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS);
      });
      expect(mutate).toHaveBeenCalledTimes(1);
      const [, params] = mutate.mock.calls[0]! as [string, unknown];
      expect(params).toMatchObject({ modelSettings: { effort: "high" }, providerAccountId: "work", switchAccount: true });
      await act(async () => {});
      expect(invalidate).toHaveBeenCalledWith({ queryKey: ["link", "dk1", "models.list"] });
      // The pick was sent: the next change is a plain one again.
      act(() => {
        result.current.configure(base);
        vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS);
      });
      expect("switchAccount" in (mutate.mock.calls[1]![1] as object)).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("writes the pick into the cached catalog at once and reads the desktop's answer back when it fails", async () => {
    const client = new QueryClient();
    const key = ["link", "dk1", "models.list", { conversationId: "c1" }];
    const other = ["link", "dk1", "models.list", { conversationId: "c2" }];
    client.setQueryData(key, makeCatalog());
    client.setQueryData(other, makeCatalog());
    const invalidate = vi.spyOn(client, "invalidateQueries");
    configureResult = () => Promise.reject(new Error("The desktop refused"));
    const failures: string[] = [];
    vi.useFakeTimers();
    try {
      const { result } = renderHook(() => useSessionConfigure("c1", (message) => failures.push(message)), {
        wrapper: ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>,
      });
      act(() => result.current.configure({ harness: "claude", model: "sonnet", modelSettings: { effort: "high" } }));
      // Before anything is sent the cache already holds the pick, for this session only.
      expect(client.getQueryData<ReturnType<typeof makeCatalog>>(key)?.current).toMatchObject({ model: "sonnet", modelSettings: { effort: "high" } });
      expect(client.getQueryData<ReturnType<typeof makeCatalog>>(other)?.current.model).toBe("opus");
      expect(result.current.status).toBe("saving");
      act(() => {
        vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS);
      });
      await act(async () => {});
      expect(failures).toEqual(["The desktop refused"]);
      expect(invalidate).toHaveBeenCalledWith({ queryKey: ["link", "dk1", "models.list"] });
      expect(result.current.status).toBe("idle");
    } finally {
      vi.useRealTimers();
    }
  });

  it("drops the previous provider's account from the cached catalog when the pick changes harness", () => {
    const client = new QueryClient();
    const key = ["link", "dk1", "models.list", { conversationId: "c1" }];
    const catalog = makeCatalog();
    client.setQueryData(key, { ...catalog, current: { ...catalog.current, providerAccountId: "work" } });
    const { result } = renderHook(() => useSessionConfigure("c1"), {
      wrapper: ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>,
    });
    const current = () => client.getQueryData<ReturnType<typeof makeCatalog>>(key)?.current;
    // Same harness, no account in the pick: the account stays.
    act(() => result.current.configure({ harness: "claude", model: "sonnet", modelSettings: {} }));
    expect(current()?.providerAccountId).toBe("work");
    // Another harness without an account of its own: the claude account must not linger.
    act(() => result.current.configure({ harness: "codex", model: "gpt-5", modelSettings: {} }));
    expect(current()).toMatchObject({ harness: "codex", model: "gpt-5" });
    expect(current()?.providerAccountId).toBeUndefined();
    // Another harness with an account: the pick's account is shown.
    act(() => result.current.configure({ harness: "claude", model: "opus", modelSettings: {}, providerAccountId: "default" }));
    expect(current()?.providerAccountId).toBe("default");
  });

  it("refreshes models.list once, on the last settle, when picks overlap", async () => {
    vi.useFakeTimers();
    try {
      const client = new QueryClient();
      const invalidate = vi.spyOn(client, "invalidateQueries");
      const answers: Array<() => void> = [];
      configureResult = () => new Promise((resolve) => answers.push(() => resolve({})));
      const { result } = renderHook(() => useSessionConfigure("c1"), {
        wrapper: ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>,
      });
      // A is sent and in flight; B is still debouncing.
      act(() => {
        result.current.configure({ harness: "claude", model: "opus", modelSettings: {} });
        vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS);
      });
      act(() => result.current.configure({ harness: "claude", model: "sonnet", modelSettings: {} }));
      await act(async () => answers[0]!());
      expect(invalidate).not.toHaveBeenCalled();
      // B is sent too; A already settled, B is the only one in flight.
      act(() => {
        vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS);
      });
      expect(answers).toHaveLength(2);
      await act(async () => answers[1]!());
      expect(invalidate).toHaveBeenCalledTimes(1);
      expect(invalidate).toHaveBeenCalledWith({ queryKey: ["link", "dk1", "models.list"] });
    } finally {
      vi.useRealTimers();
    }
  });

  it("skips the refresh of an earlier pick while a later one is still in flight", async () => {
    vi.useFakeTimers();
    try {
      const client = new QueryClient();
      const invalidate = vi.spyOn(client, "invalidateQueries");
      const answers: Array<() => void> = [];
      configureResult = () => new Promise((resolve) => answers.push(() => resolve({})));
      const { result } = renderHook(() => useSessionConfigure("c1"), {
        wrapper: ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>,
      });
      act(() => {
        result.current.configure({ harness: "claude", model: "opus", modelSettings: {} });
        vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS);
      });
      act(() => {
        result.current.configure({ harness: "claude", model: "sonnet", modelSettings: {} });
        vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS);
      });
      expect(answers).toHaveLength(2);
      await act(async () => answers[0]!());
      expect(invalidate).not.toHaveBeenCalled();
      await act(async () => answers[1]!());
      expect(invalidate).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("is saving until the desktop answers, then Saved for a moment", async () => {
    vi.useFakeTimers();
    try {
      let answer: () => void = () => {};
      configureResult = () => new Promise((resolve) => (answer = () => resolve({})));
      const { result } = renderHook(() => useSessionConfigure("c1"), { wrapper: wrap });
      expect(result.current.status).toBe("idle");
      act(() => result.current.configure({ harness: "claude", model: "sonnet", modelSettings: {} }));
      expect(result.current.status).toBe("saving");
      act(() => {
        vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS);
      });
      expect(result.current.status).toBe("saving");
      await act(async () => answer());
      expect(result.current.status).toBe("saved");
      act(() => {
        vi.advanceTimersByTime(SAVED_NOTICE_MS);
      });
      expect(result.current.status).toBe("idle");
    } finally {
      vi.useRealTimers();
    }
  });

  it("still sends, and refreshes the catalog, when the screen unmounts before the debounce ends", async () => {
    vi.useFakeTimers();
    try {
      const client = new QueryClient();
      const invalidate = vi.spyOn(client, "invalidateQueries");
      const { result, unmount } = renderHook(() => useSessionConfigure("c1"), {
        wrapper: ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>,
      });
      act(() => result.current.configure({ harness: "claude", model: "sonnet", modelSettings: {} }));
      unmount();
      expect(mutate).toHaveBeenCalledTimes(1);
      expect(mutate.mock.calls[0]![1]).toMatchObject({ conversationId: "c1", model: "sonnet" });
      // The old code relied on `mutate`'s per-call onSuccess, which React Query drops after unmount.
      await act(async () => {});
      expect(invalidate).toHaveBeenCalledWith({ queryKey: ["link", "dk1", "models.list"] });
    } finally {
      vi.useRealTimers();
    }
  });

  it("sends only the latest selection, and flushes on unmount", () => {
    vi.useFakeTimers();
    try {
      const { result, unmount } = renderHook(() => useSessionConfigure("c1"), { wrapper: wrap });
      const base = { harness: "claude", model: "opus", modelSettings: { effort: "low" } };
      act(() => {
        result.current.configure({ ...base, runtimeMode: "auto" });
        result.current.configure({ ...base, modelSettings: { effort: "high" }, runtimeMode: "auto" });
        vi.advanceTimersByTime(CONFIGURE_DEBOUNCE_MS - 1);
      });
      expect(mutate).not.toHaveBeenCalled();
      act(() => {
        vi.advanceTimersByTime(1);
      });
      expect(mutate).toHaveBeenCalledTimes(1);
      expect(mutate.mock.calls[0]![1]).toMatchObject({ modelSettings: { effort: "high" }, runtimeMode: "auto" });
      act(() => result.current.configure({ ...base, runtimeMode: "supervised" }));
      unmount();
      expect(mutate).toHaveBeenCalledTimes(2);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("useUsageLimitActions", () => {
  const latest: UsageLimit = { token: "t1", resetsAt: null, resumeAtReset: false, canResume: true, canAutoResume: true, resetLabel: "", limitation: "" };

  it("validates against the latest state and sends the session methods", async () => {
    const { result } = renderHook(() => useUsageLimitActions("c1", latest), { wrapper: wrap });
    await result.current.resume("t1");
    await result.current.resumeAtReset("t1", true);
    expect(mutateAsync).toHaveBeenNthCalledWith(1, "session.resumeUsage", { conversationId: "c1", token: "t1" });
    expect(mutateAsync).toHaveBeenNthCalledWith(2, "session.resumeUsageAtReset", { conversationId: "c1", token: "t1", enabled: true });
  });

  it("refuses a stale token, a missing state and a state that cannot resume", async () => {
    const stale = renderHook(() => useUsageLimitActions("c1", { ...latest, token: "t2" }), { wrapper: wrap });
    await expect(stale.result.current.resume("t1")).rejects.toThrow(/changed/);
    const gone = renderHook(() => useUsageLimitActions("c1", null), { wrapper: wrap });
    await expect(gone.result.current.resume("t1")).rejects.toThrow(/no longer paused/);
    const blocked = renderHook(() => useUsageLimitActions("c1", { ...latest, canResume: false }), { wrapper: wrap });
    await expect(blocked.result.current.resume("t1")).rejects.toThrow(/cannot continue/);
    expect(mutateAsync).not.toHaveBeenCalled();
  });
});

describe("default model (U-07)", () => {
  it("parses a damaged or old record safely, dropping full-access", () => {
    expect(parseDefaultModels(null)).toEqual(EMPTY_DEFAULTS);
    expect(parseDefaultModels("x")).toEqual(EMPTY_DEFAULTS);
    const parsed = parseDefaultModels({ harness: "claude", runtimeMode: "full-access", models: { claude: { model: "opus", modelSettings: { effort: "max", n: 3 } }, bad: 1 } });
    expect(parsed.runtimeMode).toBeNull();
    expect(parsed.models).toEqual({ claude: { harness: "claude", model: "opus", modelSettings: { effort: "max" }, name: "opus" } });
  });

  it("saves per desktop under defaultModel:<desktopId> and never stores full-access", async () => {
    await saveDefaultModels("dk1", { ...EMPTY_DEFAULTS, harness: "claude", runtimeMode: "full-access" as never });
    expect(await getPersistAdapter().get("defaultModel:dk1")).toMatchObject({ runtimeMode: null });
    expect((await loadDefaultModels("dk2")).harness).toBeNull();
    await getPersistAdapter().clear("dk1");
    expect((await loadDefaultModels("dk1")).harness).toBeNull();
  });

  it("startingSelection uses the saved model when listed, else the desktop's, and the saved access", () => {
    const catalog = makeCatalog("full-access");
    const saved = { harness: "codex", models: { codex: { harness: "codex", model: "gpt-5", modelSettings: { reasoningEffort: "high" }, name: "GPT-5" } }, runtimeMode: null };
    expect(startingSelection(catalog, saved)).toMatchObject({ harness: "codex", model: "gpt-5", modelSettings: { reasoningEffort: "high" }, runtimeMode: "full-access" });
    expect(startingSelection(catalog, { ...saved, models: { codex: { ...saved.models.codex, model: "gone" } } })).toEqual(currentSelection(catalog));
    expect(startingSelection(catalog, { ...saved, runtimeMode: "auto" }).runtimeMode).toBe("auto");
  });

  it("registers in the desktop-settings-sections slot", async () => {
    clearSlots();
    await import("./register");
    expect(getSlot("desktop-settings-sections")).toBe(DefaultModelSection);
    clearSlots();
  });

  it("the section saves the picked model and access for the desktop and can reset", async () => {
    const user = userEvent.setup();
    render(<DefaultModelSection desktopId="dk1" />, { wrapper: wrap });
    expect(await screen.findByText("Opus")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: /Default model/ }));
    const dialog = await screen.findByRole("dialog", { name: "Model" });
    await user.click(within(dialog).getByRole("button", { name: /Codex/ }));
    await user.click(within(dialog).getByRole("button", { name: /GPT-5/ }));
    await waitFor(async () => expect(await loadDefaultModels("dk1")).toMatchObject({ harness: "codex", models: { codex: { model: "gpt-5" } } }));
    expect(within(dialog).queryByRole("button", { name: /^Access/ })).toBeNull();
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Access: Supervised" }));
    await user.click(within(await screen.findByRole("menu")).getAllByRole("menuitemradio")[1]!);
    await waitFor(async () => expect((await loadDefaultModels("dk1")).runtimeMode).toBe("auto-accept-edits"));
    await user.click(await screen.findByRole("button", { name: "Use the desktop defaults" }));
    await waitFor(async () => expect(await loadDefaultModels("dk1")).toEqual(EMPTY_DEFAULTS));
  });

  it("without a link the row says it needs the desktop", () => {
    queryState.data = undefined;
    queryState.isError = true;
    linkStatus.value = "closed";
    render(<DefaultModelSection desktopId="dk1" />, { wrapper: wrap });
    expect(screen.getByText("Needs a connection to the desktop")).toBeTruthy();
  });

  it("with a ready link a failed catalog says the models could not load and offers Retry", async () => {
    queryState.data = undefined;
    queryState.isError = true;
    linkStatus.value = "ready";
    render(<DefaultModelSection desktopId="dk1" />, { wrapper: wrap });
    expect(screen.getByText("Could not load the models")).toBeTruthy();
    expect(screen.queryByText("Needs a connection to the desktop")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(refetch).toHaveBeenCalledTimes(1);
  });
});
