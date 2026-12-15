// W-06 screens against the real link wired to the mock desktop (dev/mockLink.ts).
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { FIXTURE_HANDLERS } from "@monoptah/mock-desktop";
import { KNOWN_CAPABILITIES } from "@monoptah/protocol";
import { catalogKey, registerPersistAdapter, MemoryPersistAdapter, type PersistAdapter } from "@/data";
import { getLinkConnection, resetLinkConnections } from "@/link";
import { clearLinkStores } from "@/link/store.ts";
import { createQueryClient } from "@/lib/queryClient";
import { createAppRouter } from "@/router";
import { clearHooks, registerSessionCapabilities } from "@/ui/hooks";
import { DesktopSwitcher } from "@/features/desktops/DesktopSwitcher";
import { clearSlots, registerSlot } from "@/ui/slots";
import { resetSessionActivity } from "./activityStore";
import { DESKTOP_ID, connectMockDesktop, emptyWorkspace, seedWorkspace, type MockLink, type MockLinkOptions } from "./dev/mockLink";
import { lastPlaceKey } from "./lastPlace";
import { resetNewSessionDrafts } from "./newSessionDraft";

/** A matchMedia stub: `wide` makes the 640 px query match. */
function stubMatchMedia(wide: boolean) {
  window.matchMedia = ((query: string) => ({
    matches: wide && query.includes("min-width: 640px"),
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  })) as unknown as typeof window.matchMedia;
}

beforeAll(() => {
  stubMatchMedia(false);
  // Radix menus and vaul use pointer capture, scrollIntoView and matchMedia, which jsdom lacks.
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => {};
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
});

let previous: PersistAdapter;
let link: MockLink;
beforeEach(() => {
  localStorage.clear();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
});
afterEach(() => {
  stubMatchMedia(false);
  resetLinkConnections();
  clearLinkStores();
  registerPersistAdapter(previous);
  resetSessionActivity();
  resetNewSessionDrafts();
  clearSlots();
  clearHooks();
  localStorage.clear();
  Object.defineProperty(window, "innerHeight", { value: 768, configurable: true, writable: true });
});

function mount(path: string, options: MockLinkOptions & { empty?: boolean } = {}) {
  link = connectMockDesktop({
    ...options,
    seed: (desktop) => {
      if (options.empty) emptyWorkspace(desktop);
      else seedWorkspace(desktop);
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

describe("catalog home", () => {
  it("lists projects, Monos and the sessions of every project of the desktop", async () => {
    mount("");
    expect(await screen.findByRole("heading", { level: 1, name: "Workspace" })).toBeInTheDocument();
    const projects = await screen.findByRole("region", { name: "Projects" });
    expect(within(projects).getByText("Example Alpha")).toBeInTheDocument();
    expect(within(projects).getByText("Gamma Service")).toBeInTheDocument();
    expect(within(screen.getByRole("region", { name: "Monos" })).getByText("Example Mono")).toBeInTheDocument();
    const sessions = screen.getByRole("region", { name: "Sessions" });
    expect((await within(sessions).findAllByTestId("session-card")).length).toBeGreaterThan(0);
    expect(within(sessions).getByRole("searchbox", { name: "Search sessions" })).toBeInTheDocument();
  });

  it("draws each Mono with the mascot and color the desktop sent, not an initial", async () => {
    mount("");
    const monos = await screen.findByRole("region", { name: "Monos" });
    const avatars = await within(monos).findAllByTestId("mono-avatar");
    const example = avatars[0] as HTMLElement;
    expect(example).toHaveAttribute("data-kind", "mascot");
    expect(example.querySelector("svg")).toHaveAttribute("data-mascot", "frog");
    // The dev seed recolors the first Mono (mockLink.ts).
    expect(example.querySelector("path")).toHaveAttribute("fill", "#7c5cff");
  });

  it("draws no sidebar of its own at 640px and up: the app shell owns it (U-02)", async () => {
    stubMatchMedia(true);
    mount("");
    await screen.findByRole("heading", { level: 1, name: "Workspace" });
    expect(screen.queryByRole("complementary")).toBeNull();
    expect(screen.queryByRole("navigation", { name: "Workspace" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Open workspace list/ })).toBeNull();
  });

  it("lists no second copy of the projects from 640px up, where the sidebar carries them", async () => {
    stubMatchMedia(true);
    mount("");
    await screen.findByRole("heading", { level: 1, name: "Workspace" });
    await screen.findByRole("region", { name: "Sessions" });
    expect(screen.queryByRole("region", { name: "Projects" })).toBeNull();
  });

  it("shows 'Make yourself at home' with a Choose projects link when nothing is shared (F-14)", async () => {
    mount("", { empty: true });
    expect(await screen.findByText("Make yourself at home.")).toBeInTheDocument();
    const choose = screen.getByRole("link", { name: "Choose projects" });
    expect(choose).toHaveAttribute("href", `/settings/desktops/${DESKTOP_ID}#desktop-projects`);
  });

  it("remembers the place for `/` (F-14)", async () => {
    mount("/p/proj-alpha");
    await screen.findByRole("heading", { level: 1, name: "Example Alpha" });
    await waitFor(() => expect(localStorage.getItem(lastPlaceKey(DESKTOP_ID))).toBe(`/d/${DESKTOP_ID}/p/proj-alpha`));
    expect(localStorage.getItem("monoptah.lastDesktop")).toBe(DESKTOP_ID);
  });
});

describe("workspace chrome", () => {
  beforeEach(() => registerSlot("desktop-switcher", DesktopSwitcher));

  it("has the drawer toggle in the top bar, before the desktop switcher, below 640px", async () => {
    mount("");
    const toggle = await screen.findByRole("button", { name: /^Open workspace list/ });
    const bar = screen.getByTestId("desktop-top-bar");
    expect(bar).toContainElement(toggle);
    const switcher = await screen.findByRole("button", { name: /^Switch desktop/ });
    expect(toggle.compareDocumentPosition(switcher) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // It is not in the page header any more.
    expect(within(screen.getByTestId("route-stub")).queryByRole("button", { name: /^Open workspace list/ })).toBeNull();
  });

  it("has no drawer toggle from 640px up, where the sidebar carries the list", async () => {
    stubMatchMedia(true);
    mount("");
    await screen.findByRole("heading", { level: 1, name: "Workspace" });
    expect(screen.queryByRole("button", { name: /^Open workspace list/ })).toBeNull();
  });

  it("keeps exactly one h1, named Workspace, with no visible title row on the home screen", async () => {
    mount("");
    await screen.findByRole("heading", { level: 1, name: "Workspace" });
    expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
    expect(screen.getByRole("heading", { level: 1 })).toHaveClass("sr-only");
    expect(within(screen.getByTestId("route-stub")).queryByRole("banner")).toBeNull();
  });

  it("does not pad the bottom of the home by 10rem", async () => {
    mount("");
    await screen.findByRole("heading", { level: 1, name: "Workspace" });
    const padded = screen.getByTestId("route-stub").firstElementChild as HTMLElement;
    expect(padded.className).not.toContain("10rem");
    expect(padded.className).toContain("pb-10");
  });

  it("clears the bottom safe-area inset itself on a phone screen without the footer bar", async () => {
    mount("/cloud");
    const padded = (await screen.findByTestId("cloud-screen")).firstElementChild as HTMLElement;
    expect(padded.className).toContain("pb-[calc(2.5rem+env(safe-area-inset-bottom))]");
    expect(padded.className).not.toContain("pb-10");
  });
});

describe("last used desktop (N-12)", () => {
  it("is remembered from a screen that is no workspace place, so `/` can bring the user back", async () => {
    mount("/cloud");
    await waitFor(() => expect(localStorage.getItem("monoptah.lastDesktop")).toBe(DESKTOP_ID));
    expect(localStorage.getItem(lastPlaceKey(DESKTOP_ID))).toBeNull();
  });
});

describe("workspace drawer (F-12)", () => {
  // The drawer's toggle lives in the /d top bar (the desktop-switcher slot), below 640 px.
  beforeEach(() => registerSlot("desktop-switcher", DesktopSwitcher));

  async function openDrawer(user: ReturnType<typeof userEvent.setup>) {
    await screen.findByRole("heading", { level: 1, name: "Workspace" });
    await user.click(screen.getByRole("button", { name: /^Open workspace list/ }));
    return screen.findByRole("navigation", { name: "Workspace" });
  }

  it("lists Monos first, then projects", async () => {
    const user = userEvent.setup();
    mount("");
    const nav = await openDrawer(user);
    await within(nav).findByText("Example Alpha");
    const labels = within(nav).getAllByRole("heading", { level: 2 }).map((h) => h.textContent);
    expect(labels).toEqual(["Monos", "Projects"]);
    const names = within(nav).getAllByRole("link").map((link) => link.textContent ?? "");
    expect(names.findIndex((t) => t.includes("Research Mono"))).toBeLessThan(names.findIndex((t) => t.includes("Example Alpha")));
  });

  it("closes when the location changes without going through a nav row (history back, router navigation)", async () => {
    const user = userEvent.setup();
    const { router } = mount("");
    await openDrawer(user);
    await act(async () => {
      await router.navigate({ to: "/d/$desktopId/cloud", params: { desktopId: DESKTOP_ID } });
    });
    await waitFor(() => expect(screen.getByRole("button", { name: /^Open workspace list/, hidden: true })).toHaveAttribute("aria-expanded", "false"));
  });

  it("closes on history back", async () => {
    const user = userEvent.setup();
    const { router } = mount("");
    await screen.findByRole("heading", { level: 1, name: "Workspace" });
    await act(async () => {
      await router.navigate({ to: "/d/$desktopId/cloud", params: { desktopId: DESKTOP_ID } });
    });
    await screen.findByTestId("cloud-screen");
    await user.click(screen.getByRole("button", { name: /^Open workspace list/ }));
    await screen.findByRole("navigation", { name: "Workspace" });
    act(() => router.history.back());
    await waitFor(() => expect(screen.getByRole("button", { name: /^Open workspace list/, hidden: true })).toHaveAttribute("aria-expanded", "false"));
  });

  it("does not reopen by itself when history back returns to the path it was opened on", async () => {
    const user = userEvent.setup();
    const { router } = mount("");
    await openDrawer(user);
    await act(async () => {
      await router.navigate({ to: "/d/$desktopId/cloud", params: { desktopId: DESKTOP_ID } });
    });
    await screen.findByTestId("cloud-screen");
    act(() => router.history.back());
    await screen.findByRole("heading", { level: 1, name: "Workspace" });
    await waitFor(() => expect(router.state.status).toBe("idle"));
    const toggle = () => screen.getByRole("button", { name: /^Open workspace list/, hidden: true });
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
  });

  it("links Desktop settings to this desktop's page in settings and All desktops to the list", async () => {
    const user = userEvent.setup();
    mount("");
    const nav = await openDrawer(user);
    expect(within(nav).getByRole("link", { name: "Desktop settings" })).toHaveAttribute("href", `/settings/desktops/${DESKTOP_ID}`);
    expect(within(nav).getByRole("link", { name: "All desktops" })).toHaveAttribute("href", "/settings/desktops");
  });

  it("offers New Mono when the desktop advertises monoTools, and it opens the create dialog on the Mono list", async () => {
    const user = userEvent.setup();
    const { router } = mount("");
    const nav = await openDrawer(user);
    await within(nav).findByText("Example Alpha");
    await waitFor(() => expect(link.desktop.capabilities).toContain("monoTools"));
    await user.click(await within(nav).findByRole("button", { name: "New Mono" }));
    await waitFor(() => expect(router.state.location.pathname).toBe(`/d/${DESKTOP_ID}/monos`));
    expect(await screen.findByTestId("create-mono")).toBeInTheDocument();
  });

  it("offers New Mono when only the catalog carries monoTools, as the real desktop sends it (capability not advertised)", async () => {
    const user = userEvent.setup();
    mount("", { capabilities: ["approvals", "cloud"] });
    expect(link.desktop.capabilities).not.toContain("monoTools");
    const nav = await openDrawer(user);
    await within(nav).findByText("Example Alpha");
    expect(await within(nav).findByRole("button", { name: "New Mono" })).toBeInTheDocument();
  });

  it("offers no New Mono when neither the catalog nor the capability carries monoTools", async () => {
    const handlers = FIXTURE_HANDLERS as unknown as Record<string, (p: never, c: never) => Record<string, unknown>>;
    const list = handlers["workspace.list"]!;
    handlers["workspace.list"] = (p, c) => ({ ...list(p, c), monoTools: false });
    try {
      const user = userEvent.setup();
      mount("", { capabilities: ["approvals", "cloud"] });
      expect(link.desktop.capabilities).not.toContain("monoTools");
      const nav = await openDrawer(user);
      await within(nav).findByText("Example Alpha");
      expect(within(nav).queryByRole("button", { name: "New Mono" })).toBeNull();
    } finally {
      handlers["workspace.list"] = list;
    }
  });

  it("has no desktop name row or Filter projects input; its one filter button is the Monos project filter", async () => {
    const user = userEvent.setup();
    mount("");
    const nav = await openDrawer(user);
    await within(nav).findByText("Example Alpha");
    expect(within(nav).queryByRole("searchbox")).toBeNull();
    expect(within(nav).queryByRole("button", { name: /^Filter projects/ })).toBeNull();
    expect(within(nav).getAllByRole("button", { name: /^Filter/ }).map((button) => button.getAttribute("aria-label"))).toEqual(["Filter Monos"]);
  });

  it("shows every Mono and project even with a narrowing filter saved by an older version", async () => {
    localStorage.setItem("monoptah.drawer.filter", JSON.stringify({ filter: "unread", show: "monos" }));
    const user = userEvent.setup();
    mount("");
    const nav = await openDrawer(user);
    await within(nav).findByText("Example Mono");
    expect(within(nav).getByText("Research Mono")).toBeInTheDocument();
    expect(within(nav).getByRole("region", { name: "Projects" })).toBeInTheDocument();
    expect(within(nav).getByText("Example Alpha")).toBeInTheDocument();
    expect(within(nav).getByText("Gamma Service")).toBeInTheDocument();
    // The old saved filter is ignored; the only filter is the Monos project filter, off (All).
    expect(within(nav).getAllByRole("button", { name: /^Filter/ }).map((button) => button.getAttribute("aria-label"))).toEqual(["Filter Monos"]);
  });

  it("puts New Mono in the Monos heading row", async () => {
    const user = userEvent.setup();
    mount("");
    const nav = await openDrawer(user);
    const monos = await within(nav).findByRole("region", { name: "Monos" });
    await waitFor(() => expect(within(monos).getByRole("button", { name: "New Mono" })).toBeInTheDocument());
    const heading = within(monos).getByRole("heading", { level: 2, name: "Monos" });
    expect(heading.parentElement).toContainElement(within(monos).getByRole("button", { name: "New Mono" }));
  });

  it("still offers New Mono in the Monos heading when there are no Monos yet", async () => {
    const user = userEvent.setup();
    mount("", {
      seed: (desktop) => {
        (desktop.world.monos() as unknown as unknown[]).length = 0;
        // The pinned Chief row is a link of its own; this test is about the Monos.
        desktop.world.chief.enabled = false;
      },
    });
    const nav = await openDrawer(user);
    await within(nav).findByText("Example Alpha");
    const monos = await within(nav).findByRole("region", { name: "Monos" });
    expect(within(monos).queryAllByRole("link")).toHaveLength(0);
    expect(within(monos).getByRole("button", { name: "New Mono" })).toBeInTheDocument();
  });

  it("renders the desktop-nav-items slot", async () => {
    registerSlot("desktop-nav-items", (props) => <a href="/cloud-x">Cloud for {String(props.desktopId).slice(0, 4)}</a>);
    const user = userEvent.setup();
    mount("");
    const nav = await openDrawer(user);
    expect(within(nav).getByRole("link", { name: "Cloud for 1111" })).toBeInTheDocument();
  });
});

describe("project sessions list (F-18, F-21, F-24)", () => {
  it("shows the project's cards in desktop order with the working label, age, branch and model", async () => {
    mount("/p/proj-alpha");
    const title = await screen.findByRole("heading", { level: 1, name: "Example Alpha" });
    // The project's avatar (the mascot of the sidebar's project row) comes before the title, hidden from assistive technology.
    const avatar = title.closest("header")?.querySelector("svg[data-mascot]");
    expect(avatar).not.toBeNull();
    expect(avatar).toHaveAttribute("aria-hidden", "true");
    expect(avatar?.getAttribute("width")).toBe("32");
    expect(avatar?.querySelector("path")?.getAttribute("fill")).toBe("#4f8cff");
    const list = await screen.findByTestId("sessions-list");
    const cards = await within(list).findAllByTestId("session-card");
    const working = cards.find((card) => card.dataset.sessionId === "sess-seed-0")!;
    expect(within(working).getByText("Working...")).toBeInTheDocument();
    expect(within(working).getByText("main")).toBeInTheDocument();
    expect(within(working).getByText("Example Model One")).toBeInTheDocument();
    expect(within(working).getByRole("link")).toHaveAttribute("href", `/d/${DESKTOP_ID}/s/sess-seed-0`);
    // An idle session shows its age instead.
    const idle = cards.find((card) => card.dataset.sessionId === "sess-seed-5")!;
    expect(within(idle).getByText(/^\d+[mhd]$/)).toBeInTheDocument();
  });

  it("has no branch chip in the session list", async () => {
    mount("/p/proj-alpha");
    await screen.findByRole("searchbox", { name: "Search sessions" });
    expect(screen.queryByRole("button", { name: /^Workspace:/ })).toBeNull();
  });

  it("virtualizes the rows and pages the next 30 in when the window reaches the end", async () => {
    mount("/p/proj-alpha");
    const list = await screen.findByTestId("sessions-list");
    await within(list).findAllByTestId("session-card");
    // 768 px of window: far fewer rows than the first page of 30 are in the DOM.
    expect(within(list).getAllByTestId("session-card").length).toBeLessThan(25);
    const connection = getLinkConnection(DESKTOP_ID);
    const offsets: number[] = [];
    const original = connection.request.bind(connection);
    connection.request = ((method: string, params: { offset?: number }, ...rest: unknown[]) => {
      if (method === "sessions.list") offsets.push(params.offset ?? 0);
      return (original as (...args: unknown[]) => unknown)(method, params, ...rest);
    }) as typeof connection.request;
    // A tall window: every row is in range, so the last page is requested.
    Object.defineProperty(window, "innerHeight", { value: 6000, configurable: true, writable: true });
    await act(async () => {
      window.dispatchEvent(new Event("resize"));
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    await waitFor(() => expect(offsets).toContain(30));
    await waitFor(() => expect(within(screen.getByTestId("sessions-list")).getAllByTestId("session-card").length).toBeGreaterThan(30));
  });

  it("searches on the desktop after a pause", async () => {
    const user = userEvent.setup();
    mount("/p/proj-alpha");
    await screen.findAllByTestId("session-card");
    await user.type(screen.getByRole("searchbox", { name: "Search sessions" }), "pagination");
    await waitFor(() => {
      const cards = screen.getAllByTestId("session-card");
      expect(cards.length).toBeGreaterThan(0);
      for (const card of cards) expect(card.textContent).toMatch(/pagination/i);
    });
    await user.clear(screen.getByRole("searchbox", { name: "Search sessions" }));
    await user.type(screen.getByRole("searchbox", { name: "Search sessions" }), "zzzz-nothing");
    expect(await screen.findByText("No matching sessions.")).toBeInTheDocument();
  });

  it("says when a project is not on this device", async () => {
    mount("/p/proj-missing");
    expect(await screen.findByText("This project is not on this device")).toBeInTheDocument();
  });

  it("session-card-badge slot renders on each card", async () => {
    registerSlot("session-card-badge", (props) => <span data-testid="badge">{(props.session as { id: string }).id.slice(-1)}</span>);
    mount("/p/proj-alpha");
    await screen.findAllByTestId("session-card");
    expect((await screen.findAllByTestId("badge")).length).toBeGreaterThan(3);
  });

  it("the card menu follows the session-capabilities predicate for the session's target", async () => {
    registerSessionCapabilities((capability, context) => context.target?.kind === "local" || context.target == null || capability === "files");
    const user = userEvent.setup();
    mount("/p/proj-alpha");
    await screen.findAllByTestId("session-card");
    const find = (id: string) => screen.getAllByTestId("session-card").find((card) => card.dataset.sessionId === id)!;
    await user.click(within(find("sess-codespace-1")).getByRole("button", { name: /Actions for/ }));
    let menu = await screen.findByRole("menu");
    expect(within(menu).getByRole("menuitem", { name: "Files" })).toBeInTheDocument();
    expect(within(menu).queryByRole("menuitem", { name: "Git" })).toBeNull();
    expect(within(menu).queryByRole("menuitem", { name: "Delete" })).toBeNull();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    await user.click(within(find("sess-local-1")).getByRole("button", { name: /Actions for/ }));
    menu = await screen.findByRole("menu");
    expect(within(menu).getByRole("menuitem", { name: "Git" })).toBeInTheDocument();
    expect(within(menu).getByRole("menuitem", { name: "Delete" })).toBeInTheDocument();
  });
});

describe("now working pill (F-28)", () => {
  it("shows the sessions at work with their status and Stop sends session.cancel", async () => {
    const user = userEvent.setup();
    mount("/p/proj-alpha");
    const pill = await screen.findByTestId("now-working");
    // A container: in the 320px session list the pill drops its artwork and shortens "1 of 3" (container query).
    expect(pill).toHaveClass("@container");
    // sess-seed-0 works; sess-seed-1 works and has a question; sess-local-approval works and waits.
    expect(within(pill).getByRole("button", { name: /working sessions/ })).toBeInTheDocument();
    const before = [...link.desktop.world.sessions.values()].filter((s) => s.busy && s.projectId === "proj-alpha").length;
    expect(before).toBeGreaterThanOrEqual(2);
    await user.click(within(pill).getByRole("button", { name: "Stop" }));
    await waitFor(() => {
      const after = [...link.desktop.world.sessions.values()].filter((s) => s.busy && s.projectId === "proj-alpha").length;
      expect(after).toBe(before - 1);
    });
  });

  it("fans the sessions out and names a question and an approval", async () => {
    const user = userEvent.setup();
    mount("/p/proj-alpha");
    const pill = await screen.findByTestId("now-working");
    await user.click(within(pill).getByRole("button", { name: /working sessions/ }));
    const rows = within(await screen.findByRole("list", { name: "Working sessions" })).getAllByRole("listitem");
    expect(rows.length).toBeGreaterThanOrEqual(2);
    expect(within(pill).getAllByText(/Has a question for you|Needs your approval/).length).toBeGreaterThan(0);
  });

  it("skips to the next session", async () => {
    const user = userEvent.setup();
    mount("/p/proj-alpha");
    const pill = await screen.findByTestId("now-working");
    const first = within(pill).getByText(/\d of \d/).textContent;
    await user.click(within(pill).getByRole("button", { name: "Skip to the next session" }));
    expect(within(pill).getByText(/\d of \d/).textContent).not.toBe(first);
  });
});

describe("read-only device", () => {
  it("shows the chip, disables Stop and New session", async () => {
    mount("/p/proj-alpha", { permission: "read" });
    expect(await screen.findByTestId("read-only-chip")).toHaveTextContent("Read only");
    const pill = await screen.findByTestId("now-working");
    expect(within(pill).getByRole("button", { name: "Stop" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "New session" })).toBeDisabled();
  });

  it("the chip is a button that asks for control", async () => {
    mount("/p/proj-alpha", { permission: "read" });
    const chip = await screen.findByTestId("read-only-chip");
    expect(chip.tagName).toBe("BUTTON");
    expect(chip).toHaveAccessibleName(/Request control/);
  });

  it("a control device has a live New session link and an enabled Stop", async () => {
    mount("/p/proj-alpha");
    expect(await screen.findByRole("link", { name: "New session" })).toHaveAttribute("href", `/d/${DESKTOP_ID}/p/proj-alpha/new`);
    const pill = await screen.findByTestId("now-working");
    expect(within(pill).getByRole("button", { name: "Stop" })).toBeEnabled();
    expect(screen.queryByTestId("read-only-chip")).toBeNull();
  });
});

/** A matchMedia stub that matches only the given queries, by exact string (F-18 uses "(min-width: 64rem)"). */
function stubQueries(matching: string[]) {
  window.matchMedia = ((query: string) => ({
    matches: matching.includes(query),
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  })) as unknown as typeof window.matchMedia;
}

describe("project screens: one layout at every width", () => {
  it.each([
    ["a phone", ["(min-width: 640px)"]],
    ["a tablet", ["(min-width: 640px)"]],
    ["a desktop", ["(min-width: 640px)", "(min-width: 64rem)"]],
  ])("on %s the project URL is the project's sessions page and New session is its own page", async (_name, queries) => {
    stubQueries(queries);
    mount("/p/proj-alpha");
    await screen.findByRole("heading", { level: 1, name: "Example Alpha" });
    expect(screen.queryByTestId("chat-new-session")).toBeNull();
    expect(screen.queryByTestId("new-session-screen")).toBeNull();
    expect(screen.getByRole("link", { name: "New session" })).toHaveAttribute("href", `/d/${DESKTOP_ID}/p/proj-alpha/new`);
  });

  it.each([
    ["below 1024 px", ["(min-width: 640px)"]],
    ["from 1024 px", ["(min-width: 640px)", "(min-width: 64rem)"]],
  ])("%s /new is the full page with its own header and a way back", async (_name, queries) => {
    stubQueries(queries);
    mount("/p/proj-alpha/new");
    expect(await screen.findByTestId("new-session-screen")).toBeInTheDocument();
    // Let the catalog arrive before the test ends, so the link is not torn down mid-handshake.
    await screen.findByText("Example Alpha");
    expect(screen.getByRole("heading", { level: 1, name: "New session" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Back" })).toBeInTheDocument();
    expect(screen.queryByTestId("chat-new-session")).toBeNull();
  });
});

describe("the sessions page does not load the New session page", () => {
  function spyRequests() {
    const methods: string[] = [];
    const connection = getLinkConnection(DESKTOP_ID);
    const original = connection.request.bind(connection);
    connection.request = ((method: string, ...rest: unknown[]) => {
      methods.push(method);
      return (original as (...args: unknown[]) => unknown)(method, ...rest);
    }) as typeof connection.request;
    return methods;
  }

  it.each([
    ["below 1024 px", ["(min-width: 640px)"]],
    ["from 1024 px", ["(min-width: 640px)", "(min-width: 64rem)"]],
  ])("sends no models.list or cloud.startOptions on the sessions URL %s", async (_name, queries) => {
    stubQueries(queries);
    mount("/p/proj-alpha");
    const methods = spyRequests();
    await screen.findByRole("heading", { level: 1, name: "Example Alpha" });
    await within(await screen.findByTestId("sessions-list")).findAllByTestId("session-card");
    expect(methods).toContain("sessions.list");
    expect(methods).not.toContain("models.list");
    expect(methods).not.toContain("cloud.startOptions");
    expect(screen.queryByTestId("new-session-screen")).toBeNull();
  });

  it("does ask for models when the New session page is on screen (the spy sees them)", async () => {
    stubQueries(["(min-width: 640px)", "(min-width: 64rem)"]);
    mount("/p/proj-alpha/new");
    const methods = spyRequests();
    await screen.findByTestId("new-session-screen");
    await waitFor(() => expect(methods).toContain("models.list"));
  });
});

describe("session list of every project: the Project filter (default All)", () => {
  function spyList() {
    const calls: Record<string, unknown>[] = [];
    const connection = getLinkConnection(DESKTOP_ID);
    const original = connection.request.bind(connection);
    connection.request = ((method: string, ...rest: unknown[]) => {
      if (method === "sessions.list") calls.push(rest[0] as Record<string, unknown>);
      return (original as (...args: unknown[]) => unknown)(method, ...rest);
    }) as typeof connection.request;
    return calls;
  }
  const crossProject = (desktop: Parameters<NonNullable<MockLinkOptions["seed"]>>[0]) => {
    desktop.world.createFolder(undefined, ["sess-local-files", "sess-sandbox-stopped"], "Across projects");
  };
  const openFilter = async (user: ReturnType<typeof userEvent.setup>) => {
    await user.click(await screen.findByRole("button", { name: /^Filter sessions/ }));
    return screen.findByRole("menu");
  };

  it("opens on All: no projectId is sent, the filter shows no active state and All projects is checked", async () => {
    const user = userEvent.setup();
    mount("");
    const calls = spyList();
    await within(await screen.findByRole("region", { name: "Sessions" })).findAllByTestId("session-card");
    expect(calls.length).toBeGreaterThan(0);
    for (const call of calls) expect("projectId" in call).toBe(false);
    const menu = await openFilter(user);
    expect(within(menu).getByRole("menuitemradio", { name: "All projects" })).toHaveAttribute("aria-checked", "true");
    expect(within(menu).getByRole("menuitemradio", { name: "Example Beta" })).toHaveAttribute("aria-checked", "false");
  });

  it("choosing a project asks the desktop for that project's sessions, and All again drops the project", async () => {
    const user = userEvent.setup();
    mount("");
    const calls = spyList();
    await within(await screen.findByRole("region", { name: "Sessions" })).findAllByTestId("session-card");
    await user.click(within(await openFilter(user)).getByRole("menuitemradio", { name: "Example Beta" }));
    await waitFor(() => expect(calls.at(-1)).toMatchObject({ projectId: "proj-beta" }));
    expect(await screen.findByRole("button", { name: "Filter sessions, on" })).toBeInTheDocument();
    const list = await screen.findByTestId("sessions-list");
    await waitFor(() => {
      const ids = within(list).getAllByTestId("session-card").map((card) => card.dataset.sessionId);
      expect(ids.length).toBeGreaterThan(0);
      // Alpha's seeded sessions are gone from the list.
      expect(ids.some((id) => id?.startsWith("sess-seed-") || id === "sess-local-1")).toBe(false);
    });
    await user.click(within(await openFilter(user)).getByRole("menuitemradio", { name: "All projects" }));
    await waitFor(() => expect("projectId" in (calls.at(-1) as object)).toBe(false));
    expect(await screen.findByRole("button", { name: "Filter sessions" })).toBeInTheDocument();
  });

  it("the Agents of the menu follow the project filter: a project with no session offers none", async () => {
    const user = userEvent.setup();
    mount("");
    await within(await screen.findByRole("region", { name: "Sessions" })).findAllByTestId("session-card");
    const all = await openFilter(user);
    expect(within(all).getAllByRole("menuitemcheckbox").length).toBeGreaterThan(0);
    await user.click(within(all).getByRole("menuitemradio", { name: "Gamma Service" }));
    await waitFor(() => expect(screen.queryByTestId("session-card")).toBeNull());
    expect(within(await openFilter(user)).queryAllByRole("menuitemcheckbox")).toHaveLength(0);
  });

  it("a desktop without allSessions lists one project at a time: the first project, no All, and never a projectless request", async () => {
    const user = userEvent.setup();
    mount("", { capabilities: KNOWN_CAPABILITIES.filter((name) => name !== "allSessions" && name !== "fileTransfer" && name !== "terminal") });
    const calls = spyList();
    await within(await screen.findByRole("region", { name: "Sessions" })).findAllByTestId("session-card");
    expect(calls.length).toBeGreaterThan(0);
    for (const call of calls) expect(call).toMatchObject({ projectId: "proj-alpha" });
    const menu = await openFilter(user);
    expect(within(menu).queryByRole("menuitemradio", { name: "All projects" })).toBeNull();
    expect(within(menu).getByRole("menuitemradio", { name: "Example Alpha" })).toHaveAttribute("aria-checked", "true");
    await user.click(within(menu).getByRole("menuitemradio", { name: "Example Beta" }));
    await waitFor(() => expect(calls.at(-1)).toMatchObject({ projectId: "proj-beta" }));
    for (const call of calls) expect(call.projectId).toBeTruthy();
  });

  it("drops a chosen project that is no longer one of the device's projects and falls back to All", async () => {
    const user = userEvent.setup();
    const { queryClient } = mount("");
    const calls = spyList();
    await within(await screen.findByRole("region", { name: "Sessions" })).findAllByTestId("session-card");
    await user.click(within(await openFilter(user)).getByRole("menuitemradio", { name: "Example Beta" }));
    await waitFor(() => expect(calls.at(-1)).toMatchObject({ projectId: "proj-beta" }));
    // The desktop stops sharing Example Beta: later catalogs no longer list it.
    const connection = getLinkConnection(DESKTOP_ID);
    const original = connection.request.bind(connection) as unknown as (method: string, ...rest: unknown[]) => Promise<Record<string, unknown>>;
    connection.request = (async (method: string, ...rest: unknown[]) => {
      const result = await original(method, ...rest);
      if (method !== "workspace.list") return result;
      return { ...result, projects: (result.projects as { id: string }[]).filter((project) => project.id !== "proj-beta") };
    }) as unknown as typeof connection.request;
    await act(async () => {
      await queryClient.invalidateQueries({ queryKey: catalogKey(DESKTOP_ID) });
    });
    await waitFor(() => expect("projectId" in (calls.at(-1) as object)).toBe(false));
    expect(within(await openFilter(user)).getByRole("menuitemradio", { name: "All projects" })).toHaveAttribute("aria-checked", "true");
  });

  it("the project list of a project's own page has no Project section: the project is fixed there", async () => {
    const user = userEvent.setup();
    mount("/p/proj-alpha");
    const menu = await openFilter(user);
    expect(within(menu).queryByRole("menuitemradio", { name: "All projects" })).toBeNull();
    expect(within(menu).getByRole("menuitemradio", { name: "All sessions" })).toBeInTheDocument();
  });

  it("groups sessions of two projects into the one global folder under All", async () => {
    mount("", { seed: crossProject });
    const folder = await screen.findByRole("region", { name: "Folder Across projects" });
    const ids = within(folder).getAllByTestId("session-card").map((card) => card.dataset.sessionId);
    expect(ids).toEqual(["sess-local-files", "sess-sandbox-stopped"]);
    // The loose list does not repeat them.
    expect(within(screen.getByRole("list", { name: "Sessions" })).queryByText("Stopped sandbox work")).toBeNull();
  });

  it("under a project filter a folder shows only that project's sessions, and is hidden when none is left", async () => {
    const user = userEvent.setup();
    mount("", { seed: crossProject });
    await screen.findByRole("region", { name: "Folder Across projects" });
    await user.click(within(await openFilter(user)).getByRole("menuitemradio", { name: "Example Beta" }));
    await waitFor(() => {
      const folder = screen.getByRole("region", { name: "Folder Across projects" });
      expect(within(folder).getAllByTestId("session-card").map((card) => card.dataset.sessionId)).toEqual(["sess-sandbox-stopped"]);
    });
    // Gamma has no session at all: neither folder is shown.
    await user.click(within(await openFilter(user)).getByRole("menuitemradio", { name: "Gamma Service" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: /^Folder / })).toBeNull());
    await user.click(within(await openFilter(user)).getByRole("menuitemradio", { name: "All projects" }));
    expect(await screen.findByRole("region", { name: "Folder Across projects" })).toBeInTheDocument();
  });
});
