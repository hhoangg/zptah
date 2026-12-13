// The context meter of the session composer over the real link wired to the mock desktop (dev/mockLink.ts), as the
// `/` menu test does: the meter on the card, Compact now, the 400K / 1M choice and New session with summary.
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { resetCollapsedToolCalls } from "@/features/transcript/toolCallsSetting";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { FIXTURE_HANDLERS, FixtureError } from "@monoptah/mock-desktop";
import { MemoryPersistAdapter, registerPersistAdapter, type PersistAdapter } from "@/data";
import { stubTranscriptLayout } from "@/features/transcript/layoutStub";
import { resetLinkConnections } from "@/link";
import { clearLinkStores } from "@/link/store.ts";
import { createQueryClient } from "@/lib/queryClient";
import { createAppRouter } from "@/router";
import { clearHooks } from "@/ui/hooks";
import { clearSlots } from "@/ui/slots";
const { toastMock } = vi.hoisted(() => ({ toastMock: vi.fn() }));
vi.mock("@/ui/sonner", () => ({ toast: toastMock }));
import { resetChatDrafts } from "@/features/composer/chatDraft";
import { resetSessionActivity } from "./activityStore";
import { resetNewSessionDrafts } from "./newSessionDraft";
import { DESKTOP_ID, connectMockDesktop, seedWorkspace, type MockLink, type MockLinkOptions } from "./dev/mockLink";

beforeAll(() => {
  window.matchMedia = ((query: string) => ({
    matches: query.includes("min-width: 640px") && query.includes("pointer: fine"),
    media: query,
    onchange: null,
    addEventListener() {},
    removeEventListener() {},
    addListener() {},
    removeListener() {},
    dispatchEvent: () => false,
  })) as never;
  stubTranscriptLayout();
  window.scrollTo = vi.fn() as never;
  let n = 0;
  URL.createObjectURL = vi.fn(() => `blob:fake-${n++}`);
  URL.revokeObjectURL = vi.fn();
  // Radix menus use pointer capture and scrollIntoView, which jsdom lacks.
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => {};
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
});

const original = { ...FIXTURE_HANDLERS };
let previous: PersistAdapter;
let link: MockLink;
beforeEach(() => {
  resetCollapsedToolCalls();
  localStorage.clear();
  toastMock.mockClear();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
});
afterEach(() => {
  Object.assign(FIXTURE_HANDLERS, original);
  resetLinkConnections();
  clearLinkStores();
  registerPersistAdapter(previous);
  resetSessionActivity();
  resetChatDrafts();
  resetNewSessionDrafts();
  clearSlots();
  clearHooks();
  localStorage.clear();
});

const SESSION = "sess-local-1";

function mount(path: string, options: MockLinkOptions = {}) {
  link = connectMockDesktop({
    ...options,
    seed: (desktop) => {
      seedWorkspace(desktop);
      options.seed?.(desktop);
    },
  });
  const queryClient = createQueryClient();
  const router = createAppRouter({ history: createMemoryHistory({ initialEntries: [`/d/${DESKTOP_ID}${path}`] }), queryClient });
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return { router, queryClient };
}

const trigger = (name: RegExp | string = /^Context: /) => screen.findByRole("button", { name });
const openMenu = async (user: ReturnType<typeof userEvent.setup>) => {
  await user.click(await trigger());
  return screen.findByRole("menu");
};

describe("the context meter of the session composer", () => {
  it("shows the use against the compact point, with the whole window as the end of the bar", async () => {
    const user = userEvent.setup();
    mount(`/s/${SESSION}`);
    expect(await trigger("Context: 351K / 400K before compact · max 1M")).toHaveTextContent("88%");
    const menu = await openMenu(user);
    expect(within(menu).getByTestId("context-tick")).toHaveStyle({ left: "40%" });
    expect(within(menu).getByRole("meter", { name: "Context used" })).toHaveAttribute("aria-valuemax", "1000000");
  });

  it("shows nothing for a session the desktop reports no usage for", async () => {
    mount("/s/sess-local-files");
    await screen.findByRole("textbox", { name: "Message" });
    expect(screen.queryByRole("button", { name: /^Context: / })).toBeNull();
  });

  it("shows nothing on a desktop that sends no meter", async () => {
    mount(`/s/${SESSION}`, {
      seed: (desktop) => void delete desktop.world.sessions.get(SESSION)!.context,
    });
    await screen.findByRole("textbox", { name: "Message" });
    expect(screen.queryByRole("button", { name: /^Context: / })).toBeNull();
  });

  it("Compact now runs the compact command of the session", async () => {
    const user = userEvent.setup();
    mount(`/s/${SESSION}`);
    const menu = await openMenu(user);
    await waitFor(() => expect(within(menu).getByTestId("context-compact")).not.toHaveAttribute("aria-disabled"));
    await user.click(within(menu).getByTestId("context-compact"));
    await waitFor(() => expect(link.desktop.world.slashState(SESSION).compactions).toBe(1));
  });

  it("Compact now is disabled with the reason while a turn runs, and runs nothing", async () => {
    const user = userEvent.setup();
    mount(`/s/${SESSION}`, { seed: (desktop) => void (desktop.world.sessions.get(SESSION)!.busy = true) });
    const menu = await openMenu(user);
    expect(within(menu).getByTestId("context-compact")).toHaveAttribute("aria-disabled", "true");
    expect(within(menu).getByTestId("context-compact-reason")).toHaveTextContent("Wait for the current turn");
    expect(within(menu).getByTestId("context-handoff")).toHaveAttribute("aria-disabled", "true");
    await user.click(within(menu).getByTestId("context-compact"));
    expect(link.desktop.world.commandRuns).toEqual([]);
  });

  it("a read-only device sees the meter but can do nothing with it", async () => {
    const user = userEvent.setup();
    mount(`/s/${SESSION}`, { permission: "read" });
    const menu = await openMenu(user);
    expect(within(menu).getByTestId("context-compact")).toHaveAttribute("aria-disabled", "true");
    expect(within(menu).getByTestId("context-handoff")).toHaveAttribute("aria-disabled", "true");
    for (const item of within(menu).getAllByRole("menuitemradio")) expect(item).toHaveAttribute("aria-disabled", "true");
    expect(link.desktop.world.sessions.get(SESSION)!.compactWindow).toBeUndefined();
  });

  it("the 1M choice goes to session.configure and the meter moves to the whole window", async () => {
    const user = userEvent.setup();
    mount(`/s/${SESSION}`);
    const menu = await openMenu(user);
    await user.click(within(menu).getAllByRole("menuitemradio")[1]!);
    await waitFor(() => expect(link.desktop.world.sessions.get(SESSION)!.compactWindow).toBe("full"));
    expect(await trigger("Context: 351K / 1M tokens")).toHaveTextContent("35%");
  });

  it("New session with summary makes a session through sessions.handoff and opens it", async () => {
    const user = userEvent.setup();
    const { router } = mount(`/s/${SESSION}`);
    const menu = await openMenu(user);
    await user.click(within(menu).getByTestId("context-handoff"));
    await waitFor(() => expect(router.state.location.pathname).toMatch(/\/s\/sess-new-\d+$/));
    const made = router.state.location.pathname.split("/").at(-1)!;
    expect(link.desktop.world.sessions.get(made)).toMatchObject({ projectId: link.desktop.world.sessions.get(SESSION)!.projectId });
    // The source is as it was.
    expect(link.desktop.world.sessions.get(SESSION)!.turns).toHaveLength(2);
  });

  it("says why when the desktop refuses the handoff and stays where it is", async () => {
    const user = userEvent.setup();
    const { router } = mount(`/s/${SESSION}`);
    FIXTURE_HANDLERS["sessions.handoff"] = () => {
      throw new FixtureError("Wait for the current turn to finish before handing off");
    };
    const menu = await openMenu(user);
    await user.click(within(menu).getByTestId("context-handoff"));
    await waitFor(() => expect(toastMock).toHaveBeenCalledWith(expect.stringContaining("Wait for the current turn")));
    expect(router.state.location.pathname).toBe(`/d/${DESKTOP_ID}/s/${SESSION}`);
  });
});
