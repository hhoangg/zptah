// U-09 (P1): the Mono chat, its menu, the Mono home list and the "Monos only" preference, against the real link
// wired to the mock desktop (sessions/dev/mockLink.ts).
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { KNOWN_CAPABILITIES } from "@monoptah/protocol";
import { FIXTURE_HANDLERS, FixtureError, type MockDesktop } from "@monoptah/mock-desktop";
import { IDBFactory } from "fake-indexeddb";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { MemoryPersistAdapter, registerPersistAdapter, type PersistAdapter } from "@/data";
import { resetLinkConnections } from "@/link";
import { clearLinkStores } from "@/link/store.ts";
import { resetSessionActivity } from "@/features/sessions/activityStore";
import { DESKTOP_ID, connectMockDesktop, seedWorkspace, type MockLink, type MockLinkOptions } from "@/features/sessions/dev/mockLink";
import { resetMonoSeen } from "@/features/sessions/monoSeen";
import { stubTranscriptLayout } from "@/features/transcript/layoutStub";
import { createQueryClient } from "@/lib/queryClient";
import { createAppRouter } from "@/router";
import { clearHooks } from "@/ui/hooks";
import { clearSlots } from "@/ui/slots";
import { WsPSettingsSections } from "@/features/themes/SettingsSections";
import { forgetDesktopLocally } from "@/features/settings/desktopLink";
import "./register";
import { MonosOnlySection } from "./MonosOnlySection";
import { REACTIONS_DB, REACTIONS_STORE, REACTION_EMOJIS, loadReactions, resetReactions, setReaction } from "./reactions";
import { MONOS_ONLY_KEY, reloadMonoPrefs, useMonoPrefs } from "./monoPrefs";
import { MONO_ACCENTS_KEY, reloadMonoAccents, setMonoAccent } from "./monoAccent";
import { outOfUsage } from "./needsYou";

beforeAll(() => {
  window.matchMedia = ((query: string) => ({ matches: false, media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never;
  stubTranscriptLayout();
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => {};
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
});

const original = { ...FIXTURE_HANDLERS };
let previous: PersistAdapter;
let link: MockLink;
beforeEach(() => {
  globalThis.indexedDB = new IDBFactory();
  resetReactions();
  localStorage.clear();
  reloadMonoPrefs();
  reloadMonoAccents();
  resetMonoSeen();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
});
const originalMatchMedia = window.matchMedia;
afterEach(() => {
  window.matchMedia = originalMatchMedia;
  Object.assign(FIXTURE_HANDLERS, original);
  resetLinkConnections();
  clearLinkStores();
  registerPersistAdapter(previous);
  resetSessionActivity();
  clearSlots();
  clearHooks();
  localStorage.clear();
});

export const MONO = "mono-example";

/** A Mono's conversation is the session `mono:<id>` of the mock desktop. */
function seedMonoChat(desktop: MockDesktop) {
  const base = desktop.world.sessions.get("sess-local-1")!;
  desktop.world.sessions.set(`mono:${MONO}`, { ...base, id: `mono:${MONO}`, turns: structuredClone(base.turns), approvals: [], script: [] } as never);
}

function mount(path: string, options: MockLinkOptions = {}) {
  link = connectMockDesktop({
    ...options,
    seed: (desktop) => {
      seedWorkspace(desktop);
      seedMonoChat(desktop);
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

const field = () => screen.findByRole("textbox", { name: "Message" });
const noDelete = () => expect(screen.queryByText(/Delete Mono/i)).toBeNull();
const noReset = () => {
  expect(screen.queryByText(/Reset conversation/i)).toBeNull();
  noDelete();
};

describe("Mono chat (F-69)", () => {
  it("says so when the Mono is not in the catalog (deleted, or no access)", async () => {
    mount("/monos/mono-does-not-exist");
    expect(await screen.findByText(/This Mono is not available on this device/)).toBeInTheDocument();
  });

  it("renders the transcript of mono:<id> under the Mono's name and sends from the composer", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}`);
    expect(await screen.findByRole("heading", { level: 1, name: "Example Mono" })).toBeInTheDocument();
    expect(await screen.findByText("Done. This is canned example output.")).toBeInTheDocument();
    await user.type(await field(), "Hello Mono");
    await user.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(JSON.stringify(link.desktop.world.sessions.get(`mono:${MONO}`)!.turns)).toContain("Hello Mono"));
  });

  it("shows the empty state of a Mono with no messages", async () => {
    mount(`/monos/${MONO}`, { seed: (desktop) => void (desktop.world.sessions.get(`mono:${MONO}`)!.turns = []) });
    expect(await screen.findByTestId("mono-empty")).toHaveTextContent("Example Mono");
  });

  it("a read-only device cannot send", async () => {
    mount(`/monos/${MONO}`, { permission: "read" });
    expect(await field()).toBeDisabled();
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    expect(screen.getByTestId("read-only-chip")).toBeInTheDocument();
  });

  it("draws the chat in the accent picked for this Mono, kept on this browser only", async () => {
    setMonoAccent(DESKTOP_ID, MONO, "violet");
    expect(JSON.parse(localStorage.getItem(MONO_ACCENTS_KEY) ?? "{}")).toEqual({ [`${DESKTOP_ID}:${MONO}`]: "violet" });
    mount(`/monos/${MONO}`);
    const screenRoot = await screen.findByTestId("route-stub");
    expect(screenRoot.style.getPropertyValue("--accent-color")).toMatch(/^#/);
  });
});

describe("Mono header (F-70)", () => {
  const phone = () => { window.matchMedia = ((query: string) => ({ matches: false, media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never; };
  const wideScreen = () => { window.matchMedia = ((query: string) => ({ matches: /min-width/.test(query), media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never; };

  it.each([["a phone", phone], ["a wide screen", wideScreen]])("has one details link, no actions menu and no reset or delete on %s", async (_name, setScreen) => {
    setScreen();
    mount(`/monos/${MONO}`);
    expect(await screen.findByRole("link", { name: "Mono profile" })).toHaveAttribute("href", `/d/${DESKTOP_ID}/monos/${MONO}/profile`);
    expect(screen.queryByTestId("beta-badge")).toBeNull();
    expect(screen.queryByRole("button", { name: "Mono actions" })).toBeNull();
    noReset();
    expect(screen.queryByText("Settings", { selector: "a" })).toBeNull();
  });

  it("has the Back link to the Mono list on a phone", async () => {
    phone();
    mount(`/monos/${MONO}`);
    expect(await screen.findByRole("link", { name: "Back" })).toHaveAttribute("href", `/d/${DESKTOP_ID}`);
  });

  it("has no Back link from 640px up", async () => {
    wideScreen();
    mount(`/monos/${MONO}`);
    await screen.findByRole("link", { name: "Mono profile" });
    expect(screen.queryByRole("link", { name: "Back" })).toBeNull();
  });

  it("shows a Settings action instead of the profile link when monoTools is off", async () => {
    const handler = FIXTURE_HANDLERS["workspace.list"] as (p: never, c: never) => Record<string, unknown>;
    (FIXTURE_HANDLERS as Record<string, unknown>)["workspace.list"] = ((p: never, c: never) => ({ ...handler(p, c), monoTools: false })) as never;
    mount(`/monos/${MONO}`, { capabilities: KNOWN_CAPABILITIES.filter((name) => name !== "monoTools") });
    const links = await screen.findAllByRole("link", { name: "Settings" });
    expect(links.some((link) => link.getAttribute("href") === `/settings/desktops/${DESKTOP_ID}` && link.textContent === "Settings")).toBe(true);
    expect(screen.queryByRole("button", { name: "Mono actions" })).toBeNull();
  });
});

describe("Compact now in a Mono chat", () => {
  const withPhase = (phase: string) => {
    const handler = FIXTURE_HANDLERS["workspace.list"] as (p: never, c: never) => { monos: Record<string, unknown>[] };
    (FIXTURE_HANDLERS as Record<string, unknown>)["workspace.list"] = ((p: never, c: never) => {
      const list = handler(p, c);
      return { ...list, monos: list.monos.map((mono) => ({ ...mono, compactPhase: phase })) };
    }) as never;
  };

  it("sends the compact command for mono:<id> and keeps the desktop's own reasons", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}`);
    await user.click(await screen.findByRole("button", { name: "Compact now" }));
    await waitFor(() => expect(link.desktop.world.commandRuns).toEqual([{ conversationId: `mono:${MONO}`, command: "compact" }]));
  });

  it.each([
    ["checkpoint", "Saving checkpoint…"],
    ["compacting", "Compacting…"],
  ])("shows the %s step and no button while it runs", async (phase, text) => {
    withPhase(phase);
    mount(`/monos/${MONO}`);
    expect(await screen.findByTestId("mono-compact-phase")).toHaveTextContent(text);
    expect(screen.queryByRole("button", { name: "Compact now" })).toBeNull();
  });

  it("offers nothing to a read-only device", async () => {
    mount(`/monos/${MONO}`, { permission: "read" });
    await screen.findByTestId("read-only-chip");
    expect(screen.queryByRole("button", { name: "Compact now" })).toBeNull();
  });
});

describe("Mono home (F-13)", () => {
  it("lists the Monos newest first with a context menu that resets but never deletes", async () => {
    mount("/monos");
    const rows = await screen.findAllByTestId("mono-row");
    expect(rows.map((row) => row.textContent)).toEqual([expect.stringContaining("Example Mono"), expect.stringContaining("Research Mono")]);
    expect(rows[0]).toHaveAttribute("data-unread", "true");
    fireEvent.contextMenu(rows[0]!);
    const menu = await screen.findByRole("menu");
    expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["Mark as read", "View details", "Hide", "Reset conversation"]);
    noDelete();
  });

  it("offers no reset to a read-only device or a desktop without monoReset", async () => {
    mount("/monos", { permission: "read" });
    fireEvent.contextMenu((await screen.findAllByTestId("mono-row"))[0]!);
    expect(within(await screen.findByRole("menu")).getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["Mark as read", "View details", "Hide"]);
    noReset();
  });

  it("offers no reset when the desktop does not advertise monoReset", async () => {
    mount("/monos", { capabilities: KNOWN_CAPABILITIES.filter((name) => name !== "monoReset" && name !== "terminal") });
    fireEvent.contextMenu((await screen.findAllByTestId("mono-row"))[0]!);
    expect(within(await screen.findByRole("menu")).getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["Mark as read", "View details", "Hide"]);
    noReset();
  });

  it("marks an idle Mono unread, then read again", async () => {
    const user = userEvent.setup();
    mount("/monos", { seed: (desktop) => void ((desktop.world.monos() as unknown as Array<Record<string, unknown>>)[1]!.status = "idle") });
    const research = (await screen.findAllByTestId("mono-row")).find((row) => row.textContent?.includes("Research Mono"))!;
    expect(research).not.toHaveAttribute("data-unread");
    fireEvent.contextMenu(research);
    await user.click(await screen.findByRole("menuitem", { name: "Mark as unread" }));
    await waitFor(() => expect(research).toHaveAttribute("data-unread", "true"));
    fireEvent.contextMenu(research);
    await user.click(await screen.findByRole("menuitem", { name: "Mark as read" }));
    await waitFor(() => expect(research).not.toHaveAttribute("data-unread"));
  });

  it("hides a Mono and restores it, device-locally", async () => {
    const user = userEvent.setup();
    mount("/monos");
    const research = (await screen.findAllByTestId("mono-row")).find((row) => row.textContent?.includes("Research Mono"))!;
    fireEvent.contextMenu(research);
    await user.click(await screen.findByRole("menuitem", { name: "Hide" }));
    await waitFor(() => expect(screen.queryByText("Research Mono")).toBeNull());
    expect(JSON.parse(localStorage.getItem("monoptah.hiddenMonos") ?? "{}")).toEqual({ [DESKTOP_ID]: ["mono-two"] });
    await user.click(screen.getByRole("button", { name: /Hidden \(1\)/ }));
    await user.click(screen.getByRole("button", { name: "Show Research Mono" }));
    expect(await screen.findByText("Research Mono")).toBeInTheDocument();
  });
});

describe("Monos only setting (F-13)", () => {
  it("is offered in the settings page, now that the workspace home reads it", () => {
    render(<WsPSettingsSections />);
    expect(screen.getByRole("switch", { name: "Monos only" })).toBeInTheDocument();
  });

  it("is a switch stored as monoptah.monosOnly", async () => {
    const user = userEvent.setup();
    render(<MonosOnlySection />);
    const toggle = screen.getByRole("switch", { name: "Monos only" });
    expect(toggle).toHaveAttribute("aria-checked", "false");
    await user.click(toggle);
    expect(toggle).toHaveAttribute("aria-checked", "true");
    expect(localStorage.getItem(MONOS_ONLY_KEY)).toBe("1");
    expect(useMonoPrefs.getState().monosOnly).toBe(true);
  });
});

describe("Monos only home (F-13)", () => {
  it("shows the project and session home while the preference is off", async () => {
    mount("");
    expect(await screen.findByRole("region", { name: "Projects" })).toBeInTheDocument();
    expect(screen.queryByTestId("mono-home")).toBeNull();
  });

  it("shows the Mono list instead of projects when it is on, and follows the switch in settings", async () => {
    localStorage.setItem(MONOS_ONLY_KEY, "1");
    reloadMonoPrefs();
    mount("");
    expect(await screen.findByTestId("mono-home")).toBeInTheDocument();
    expect(await screen.findAllByTestId("mono-row")).not.toHaveLength(0);
    expect(screen.queryByRole("region", { name: "Projects" })).toBeNull();
    expect(screen.queryByRole("region", { name: "Recent sessions" })).toBeNull();
    act(() => useMonoPrefs.getState().setMonosOnly(false));
    expect(await screen.findByRole("region", { name: "Projects" })).toBeInTheDocument();
  });
});

describe("forgetting a desktop (F-71)", () => {
  it("wipes its stored reactions", async () => {
    loadReactions(DESKTOP_ID);
    setReaction(DESKTOP_ID, MONO, "t1:0", "\u{1F525}");
    await waitFor(async () => expect(JSON.stringify(await storedReactions(DESKTOP_ID))).toContain("\u{1F525}"));
    await forgetDesktopLocally(DESKTOP_ID);
    await waitFor(async () => expect(await storedReactions(DESKTOP_ID)).toBeUndefined());
  });
});

/** What this browser stored for `desktopId` in the reactions database. */
function storedReactions(desktopId: string): Promise<unknown> {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open(REACTIONS_DB, 1);
    open.onsuccess = () => {
      const request = open.result.transaction(REACTIONS_STORE, "readonly").objectStore(REACTIONS_STORE).get(desktopId);
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    };
    open.onerror = () => reject(open.error);
  });
}

describe("message actions (F-71)", () => {
  const reply = () => screen.findByText("Done. This is canned example output.");

  it("offers 12 reactions on a Mono message and keeps the pick in IndexedDB, not on the desktop", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}`);
    fireEvent.contextMenu(await reply());
    const menu = await screen.findByRole("menu");
    const group = within(menu).getByRole("group", { name: "Reactions" });
    expect(within(group).getAllByRole("menuitem")).toHaveLength(12);
    expect(REACTION_EMOJIS).toHaveLength(12);
    await user.click(within(group).getByRole("menuitem", { name: "React \u{1F525}" }));
    const badge = await screen.findByTestId("message-reaction");
    expect(badge).toHaveTextContent("\u{1F525}");
    expect(badge.closest("[data-chat-message-role]")).not.toBeNull();
    await waitFor(async () => expect(JSON.stringify(await storedReactions(DESKTOP_ID))).toContain("\u{1F525}"));
    // Never sent to the desktop: the conversation holds no reaction.
    expect(JSON.stringify(link.desktop.world.sessions.get(`mono:${MONO}`)!.turns)).not.toContain("\u{1F525}");
    // A reload of the page reads it back.
    resetReactions();
    loadReactions(DESKTOP_ID);
    await waitFor(() => expect(screen.getByTestId("message-reaction")).toHaveTextContent("\u{1F525}"));
  });

  it("replies with the message quoted and marks the Mono unread", async () => {
    const user = userEvent.setup();
    const { router } = mount(`/monos/${MONO}`);
    fireEvent.contextMenu(await reply());
    await user.click(await screen.findByRole("menuitem", { name: "Reply" }));
    expect(await screen.findByTestId("reply-bar")).toHaveTextContent("Replying to: Done. This is canned example output.");
    await user.type(await field(), "Thanks");
    await user.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(JSON.stringify(link.desktop.world.sessions.get(`mono:${MONO}`)!.turns)).toContain("> Done. This is canned example output.\\n\\nThanks"));
    expect(screen.queryByTestId("reply-bar")).toBeNull();
    fireEvent.contextMenu(await reply());
    await user.click(await screen.findByRole("menuitem", { name: "Mark unread" }));
    await waitFor(() => expect(router.state.location.pathname).toBe(`/d/${DESKTOP_ID}`));
    // Opening the chat had marked it seen; now the Mono list shows it unread again.
    await router.navigate({ to: "/d/$desktopId/monos", params: { desktopId: DESKTOP_ID } });
    const row = (await screen.findAllByTestId("mono-row")).find((candidate) => candidate.textContent?.includes("Example Mono"))!;
    expect(row).toHaveAttribute("data-unread", "true");
  });

  it("copies the message text", async () => {
    const user = userEvent.setup();
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    mount(`/monos/${MONO}`);
    fireEvent.contextMenu(await reply());
    await user.click(await screen.findByRole("menuitem", { name: "Copy" }));
    expect(writeText).toHaveBeenCalledWith("Done. This is canned example output.");
  });

  it("gives a read-only device Mark unread and Copy only: no reactions, no reply", async () => {
    mount(`/monos/${MONO}`, { permission: "read" });
    fireEvent.contextMenu(await reply());
    const menu = await screen.findByRole("menu");
    expect(within(menu).queryByRole("group", { name: "Reactions" })).toBeNull();
    expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["Mark unread", "Copy"]);
  });
});

describe("message actions on touch, from the keyboard and with the native menu (F-71)", () => {
  const reply = () => screen.findByText("Done. This is canned example output.");
  const messageOf = async () => (await reply()).closest<HTMLElement>("[data-chat-message-role]")!;

  it("opens from a long press on touch, where iOS fires no contextmenu", async () => {
    mount(`/monos/${MONO}`);
    const message = await messageOf();
    fireEvent.pointerDown(message, { pointerType: "touch", button: 0 });
    // Radix opens the menu from a 700 ms pointerdown timer.
    expect(await screen.findByRole("menu", undefined, { timeout: 2000 })).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Copy" })).toBeInTheDocument();
  });

  it("the shared long press (500 ms) opens the menu with a haptic tick", async () => {
    const vibrate = vi.fn();
    Object.defineProperty(navigator, "vibrate", { value: vibrate, configurable: true, writable: true });
    mount(`/monos/${MONO}`);
    const message = await messageOf();
    fireEvent.pointerDown(message, { pointerType: "touch", pointerId: 1, isPrimary: true, button: 0, clientX: 20, clientY: 20 });
    expect(await screen.findByRole("menu", undefined, { timeout: 2000 })).toBeInTheDocument();
    expect(vibrate).toHaveBeenCalledTimes(1);
    Reflect.deleteProperty(navigator, "vibrate");
  });

  it("a long press on a selection keeps the native menu: no haptic tick, and the next click is not swallowed", async () => {
    const vibrate = vi.fn();
    Object.defineProperty(navigator, "vibrate", { value: vibrate, configurable: true, writable: true });
    mount(`/monos/${MONO}`);
    const message = await messageOf();
    const selection = vi.spyOn(window, "getSelection").mockReturnValue({ isCollapsed: false, anchorNode: message } as unknown as Selection);
    const clicked = vi.fn();
    document.addEventListener("click", clicked);
    fireEvent.pointerDown(message, { pointerType: "touch", pointerId: 1, isPrimary: true, button: 0, clientX: 20, clientY: 20 });
    await new Promise((resolve) => setTimeout(resolve, 650));
    fireEvent.pointerUp(message, { pointerType: "touch", pointerId: 1, isPrimary: true, button: 0 });
    fireEvent.click(message);
    expect(vibrate).not.toHaveBeenCalled();
    expect(screen.queryByRole("menu")).toBeNull();
    expect(clicked).toHaveBeenCalledTimes(1);
    document.removeEventListener("click", clicked);
    selection.mockRestore();
    Reflect.deleteProperty(navigator, "vibrate");
  });

  it("does not open from a long press outside a message", async () => {
    mount(`/monos/${MONO}`);
    const message = await messageOf();
    fireEvent.pointerDown(message.closest("[data-turn-id]")!, { pointerType: "touch", button: 0 });
    await new Promise((resolve) => setTimeout(resolve, 900));
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("opens from the keyboard through the Message actions button", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}`);
    const button = await within(await messageOf()).findByRole("button", { name: "Message actions" });
    button.focus();
    await user.keyboard("{Enter}");
    expect(await screen.findByRole("menu")).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Reply" })).toBeInTheDocument();
    // The button is not part of what Copy copies.
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    await user.click(screen.getByRole("menuitem", { name: "Copy" }));
    expect(writeText).toHaveBeenCalledWith("Done. This is canned example output.");
  });

  it("keeps the hidden Message actions button out of the layout (only paint classes outside focus-visible)", async () => {
    mount(`/monos/${MONO}`);
    const button = await within(await messageOf()).findByRole("button", { name: "Message actions" });
    // Outside `focus-visible:` the button is exactly sr-only (a 1px clipped box) plus paint and flex alignment. A margin,
    // padding, size, inset, translate or min-size there pushed its box (24px with padding) past the right edge on
    // phones and made the whole transcript scroll sideways. A new resting class has to be added here on purpose.
    const resting = button.className.split(/\s+/).filter((token) => token && !token.includes("focus-visible:"));
    expect(resting.sort()).toEqual(["bg-fill", "gap-1.5", "items-center", "rounded-pill", "sr-only", "text-muted-text", "text-small"].sort());
  });

  it("opens from Shift+F10 and the Menu key on a focused part of a message", async () => {
    mount(`/monos/${MONO}`);
    const button = await within(await messageOf()).findByRole("button", { name: "Message actions" });
    fireEvent.keyDown(button, { key: "F10", shiftKey: true });
    expect(await screen.findByRole("menu")).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    fireEvent.keyDown(button, { key: "ContextMenu" });
    expect(await screen.findByRole("menu")).toBeInTheDocument();
  });

  it("keeps the browser's menu when text is selected in the message", async () => {
    mount(`/monos/${MONO}`);
    const message = await messageOf();
    window.getSelection()?.selectAllChildren(message);
    const notPrevented = fireEvent.contextMenu(await reply());
    expect(notPrevented).toBe(true);
    expect(screen.queryByRole("menu")).toBeNull();
    window.getSelection()?.removeAllRanges();
  });

  it("keeps the browser's menu on a link inside a message", async () => {
    mount(`/monos/${MONO}`);
    const message = await messageOf();
    const link = document.createElement("a");
    link.href = "https://example.com/";
    link.textContent = "a link";
    message.append(link);
    expect(fireEvent.contextMenu(link)).toBe(true);
    expect(screen.queryByRole("menu")).toBeNull();
  });
});

describe("Mono chat cards", () => {
  const prompt = {
    requestId: 7,
    autoResolveAt: Date.now() + 120_000,
    questions: [{ id: "q1", prompt: "Which branch?", multiSelect: false, allowCustom: true, options: [{ id: "main", label: "main" }, { id: "dev", label: "dev" }] }],
  };
  const usage = { token: "tok", resetsAt: null, resumeAtReset: false, canResume: true, canAutoResume: false, resetLabel: "in 2 hours", limitation: "Usage limit reached" };

  function withFrame(extra: (first: boolean) => Record<string, unknown>) {
    return (desktop: MockDesktop) => {
      const next = desktop.world.nextFrame.bind(desktop.world);
      desktop.world.nextFrame = (id, cursor) => {
        const first = cursor.first;
        const frame = next(id, cursor);
        return frame && id === `mono:${MONO}` ? ({ ...frame, ...extra(first) } as typeof frame) : frame;
      };
    };
  }

  it("shows the pending question above the composer", async () => {
    mount(`/monos/${MONO}`, { seed: withFrame((first) => (first ? { question: prompt } : {})) });
    const card = await screen.findByTestId("question-card");
    expect(card).toHaveTextContent("Which branch?");
    expect(within(screen.getByTestId("composer-region")).getByTestId("question-card")).toBe(card);
  });

  it("shows the usage limit card above the composer", async () => {
    mount(`/monos/${MONO}`, { seed: withFrame(() => ({ usageLimit: usage })) });
    expect(await screen.findByTestId("usage-limit-card")).toBeInTheDocument();
  });

  it("opens a document card on the Mono's document page, not a dialog", async () => {
    const user = userEvent.setup();
    const { router } = mount(`/monos/${MONO}`, {
      seed: (desktop) => {
        desktop.world.sessions.get(`mono:${MONO}`)!.turns.push({ id: "t-doc", stampAt: Date.now(), items: [{ type: "document", id: "dd1", documentId: "doc-0", title: "Plan", kind: "md" }] } as never);
      },
    });
    await user.click(await screen.findByRole("button", { name: "Open document Plan" }));
    await waitFor(() => expect(router.state.location.pathname).toBe(`/d/${DESKTOP_ID}/monos/${MONO}/profile/file/doc-0`));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("quotes a reply on one line, cut at 280 characters", async () => {
    const user = userEvent.setup();
    const long = `Line  one   ${"x".repeat(400)}`;
    mount(`/monos/${MONO}`, {
      seed: (desktop) => {
        const turn = desktop.world.sessions.get(`mono:${MONO}`)!.turns.find((candidate) => candidate.items.some((item) => item.type === "text"))!;
        (turn.items.find((item) => item.type === "text") as unknown as { text: string }).text = long;
      },
    });
    fireEvent.contextMenu(await screen.findByText(/Line one/));
    await user.click(await screen.findByRole("menuitem", { name: "Reply" }));
    await user.type(await field(), "ok");
    await user.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(JSON.stringify(link.desktop.world.sessions.get(`mono:${MONO}`)!.turns)).toContain("\\n\\nok"));
    const sent = JSON.stringify(link.desktop.world.sessions.get(`mono:${MONO}`)!.turns);
    const quote = /> (Line one x+)…\\n\\nok/.exec(sent);
    expect(quote).not.toBeNull();
    // 279 characters and an ellipsis.
    expect(quote![1]!).toHaveLength(279);
  });

  it("offers a profile action in the header when the desktop allows Mono tools", async () => {
    mount(`/monos/${MONO}`);
    expect(await screen.findByRole("link", { name: "Mono profile" })).toHaveAttribute("href", `/d/${DESKTOP_ID}/monos/${MONO}/profile`);
  });
});

describe("Mono home status", () => {
  it("says when a Mono out of usage goes on, and asks for nothing when it does so by itself", async () => {
    const resetsAt = Date.now() + 3_600_000;
    mount("/monos", {
      seed: (desktop) => {
        const monos = desktop.world.monos() as unknown as Array<Record<string, unknown>>;
        monos[0]!.status = "needs-you";
        monos[0]!.needsYou = { reason: "usageLimit", resetsAt, resumeAtReset: true };
        monos[1]!.status = "needs-you";
        monos[1]!.needsYou = { reason: "usageLimit", resetsAt: null, resumeAtReset: false };
      },
    });
    const rows = await screen.findAllByTestId("mono-row");
    const resumes = rows.find((row) => row.textContent?.includes("Example Mono"))!;
    const stops = rows.find((row) => row.textContent?.includes("Research Mono"))!;
    expect(within(resumes).getByText(outOfUsage(resetsAt))).not.toHaveClass("text-caution");
    expect(within(stops).getByText("Out of usage")).toHaveClass("text-caution");
  });

  it("shows Needs you in the caution colour, and only a working Mono as working", async () => {
    mount("/monos", {
      seed: (desktop) => {
        const monos = desktop.world.monos() as unknown as Array<Record<string, unknown>>;
        monos[0]!.status = "needs-you";
        monos[1]!.status = "working";
      },
    });
    const rows = await screen.findAllByTestId("mono-row");
    const needs = rows.find((row) => row.textContent?.includes("Example Mono"))!;
    const working = rows.find((row) => row.textContent?.includes("Research Mono"))!;
    expect(within(needs).getByText("Needs you")).toHaveClass("text-caution");
    expect(needs).not.toHaveTextContent("Working");
    expect(working).toHaveTextContent("Working...");
  });

  it("keeps the Hidden line a 44px target", async () => {
    mount("/monos");
    const research = (await screen.findAllByTestId("mono-row")).find((row) => row.textContent?.includes("Research Mono"))!;
    fireEvent.contextMenu(research);
    await userEvent.setup().click(await screen.findByRole("menuitem", { name: "Hide" }));
    expect(await screen.findByRole("button", { name: /Hidden \(1\)/ })).toHaveClass("min-h-11");
  });
});

describe("reactions store (F-71)", () => {
  const seedStored = (desktopId: string, value: unknown) =>
    new Promise<void>((resolve, reject) => {
      const open = indexedDB.open(REACTIONS_DB, 1);
      open.onupgradeneeded = () => open.result.createObjectStore(REACTIONS_STORE);
      open.onsuccess = () => {
        const tx = open.result.transaction(REACTIONS_STORE, "readwrite");
        tx.objectStore(REACTIONS_STORE).put(value, desktopId);
        tx.oncomplete = () => {
          open.result.close();
          resolve();
        };
        tx.onerror = () => reject(tx.error);
      };
      open.onerror = () => reject(open.error);
    });

  it("lives in a database under the monoptah. prefix", () => {
    expect(REACTIONS_DB).toBe("monoptah.monoReactions");
  });

  it("does not overwrite the stored reactions when one is set before they were read", async () => {
    await seedStored("desk-x", { [MONO]: { "t1#0": "\u{1F44D}" } });
    setReaction("desk-x", MONO, "t2#0", "\u{1F525}");
    await waitFor(async () => {
      const stored = JSON.stringify(await storedReactions("desk-x"));
      expect(stored).toContain("\u{1F525}");
      expect(stored).toContain("\u{1F44D}");
    });
  });
});

describe("New Mono and its projects", () => {
  const handlers = FIXTURE_HANDLERS as unknown as Record<string, (p: never, c: never) => unknown>;
  const saved = { update: handlers["mono.update"], list: handlers["workspace.list"] };
  let updates: Array<Record<string, unknown>>;
  afterEach(() => {
    handlers["mono.update"] = saved.update!;
    handlers["workspace.list"] = saved.list!;
  });
  beforeEach(() => {
    updates = [];
    handlers["mono.update"] = ((p: Record<string, unknown>) => {
      updates.push(p);
      return {};
    }) as never;
  });

  it("New Mono preselects a project, assigns it with the look, and still works with none ticked", async () => {
    const user = userEvent.setup();
    mount("/monos");
    await user.click(await screen.findByRole("button", { name: "New Mono" }));
    const dialog = await screen.findByTestId("create-mono");
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "Scout");
    const projects = within(within(dialog).getByTestId("create-mono-projects")).getAllByRole("checkbox");
    await waitFor(() => expect(projects[0]).toBeChecked());
    const create = within(dialog).getByRole("button", { name: "Create" });
    expect(create).toBeEnabled();
    await user.click(projects[0]!);
    expect(create).toBeEnabled();
    await user.click(projects[0]!);
    await user.click(create);
    await waitFor(() => expect(updates).toHaveLength(1));
    expect(updates[0]).toMatchObject({ monoId: "mono-created", name: "Scout", addProject: "proj-alpha" });
  });

  it("creates a Mono without a project when the desktop shows this browser none (empty selection)", async () => {
    const user = userEvent.setup();
    const catalog = handlers["workspace.list"]!;
    handlers["workspace.list"] = ((p: never, c: never) => ({ ...(catalog(p, c) as object), projects: [] })) as never;
    mount("/monos");
    await user.click(await screen.findByRole("button", { name: "New Mono" }));
    const dialog = await screen.findByTestId("create-mono");
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "Scout");
    const group = within(dialog).getByTestId("create-mono-projects");
    expect(await within(group).findByText(/sees no projects/)).toBeInTheDocument();
    const create = within(dialog).getByRole("button", { name: "Create" });
    expect(create).toBeEnabled();
    await user.click(create);
    await waitFor(() => expect(updates).toHaveLength(1));
    expect(updates[0]).toMatchObject({ monoId: "mono-created", name: "Scout" });
    expect(updates[0]).not.toHaveProperty("addProject");
  });

  it("lists a Mono without a project with a No project mark", async () => {
    const catalog = handlers["workspace.list"]!;
    handlers["workspace.list"] = ((p: never, c: never) => {
      const result = catalog(p, c) as { monos: Array<{ projectIds: string[] }> };
      return { ...result, monos: result.monos.map((mono) => ({ ...mono, projectIds: [] })) };
    }) as never;
    mount("/monos");
    expect((await screen.findAllByTestId("mono-row-no-project"))[0]).toHaveTextContent("No project");
  });

  it("offers only local projects, even when a remote-machine project comes first", async () => {
    const user = userEvent.setup();
    const catalog = handlers["workspace.list"]!;
    handlers["workspace.list"] = ((p: never, c: never) => {
      const result = catalog(p, c) as { projects: Array<Record<string, unknown>> };
      return { ...result, projects: [{ ...result.projects[0], id: "remote-0123456789abcdef", name: "Far machine" }, ...result.projects] };
    }) as never;
    mount("/monos");
    await user.click(await screen.findByRole("button", { name: "New Mono" }));
    const dialog = await screen.findByTestId("create-mono");
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "Scout");
    const group = within(dialog).getByTestId("create-mono-projects");
    expect(within(group).queryByRole("checkbox", { name: "Far machine" })).toBeNull();
    await waitFor(() => expect(within(group).getByRole("checkbox", { name: "Example Alpha" })).toBeChecked());
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    await waitFor(() => expect(updates).toHaveLength(1));
    expect(updates[0]).toMatchObject({ addProject: "proj-alpha" });
  });

  it("keeps the projects changeable after a failed save, and retries with the new choice", async () => {
    const user = userEvent.setup();
    handlers["mono.update"] = ((p: Record<string, unknown>) => {
      updates.push(p);
      if (updates.length === 1) throw new FixtureError("Project is no longer available");
      return {};
    }) as never;
    mount("/monos");
    await user.click(await screen.findByRole("button", { name: "New Mono" }));
    const dialog = await screen.findByTestId("create-mono");
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "Scout");
    const group = within(dialog).getByTestId("create-mono-projects");
    await waitFor(() => expect(within(group).getByRole("checkbox", { name: "Example Alpha" })).toBeChecked());
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await within(dialog).findByText("Project is no longer available")).toBeInTheDocument();
    const beta = within(group).getByRole("checkbox", { name: "Example Beta" });
    const alpha = within(group).getByRole("checkbox", { name: "Example Alpha" });
    expect(beta).toBeEnabled();
    await user.click(alpha);
    await user.click(beta);
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    await waitFor(() => expect(updates).toHaveLength(2));
    expect(updates[1]).toMatchObject({ monoId: "mono-created", name: "Scout", addProject: "proj-beta" });
  });

  it("after a partial save, a retry skips the project already added and removes one that was unticked", async () => {
    const user = userEvent.setup();
    handlers["mono.update"] = ((p: Record<string, unknown>) => {
      updates.push(p);
      if (p.addProject === "proj-beta" && updates.filter((u) => u.addProject === "proj-beta").length === 1) throw new FixtureError("Project is no longer available");
      return {};
    }) as never;
    mount("/monos");
    await user.click(await screen.findByRole("button", { name: "New Mono" }));
    const dialog = await screen.findByTestId("create-mono");
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "Scout");
    const group = within(dialog).getByTestId("create-mono-projects");
    await waitFor(() => expect(within(group).getByRole("checkbox", { name: "Example Alpha" })).toBeChecked());
    await user.click(within(group).getByRole("checkbox", { name: "Example Beta" }));
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await within(dialog).findByText("Project is no longer available")).toBeInTheDocument();
    // Alpha went through, Beta failed: untick Alpha, keep Beta, retry.
    await user.click(within(group).getByRole("checkbox", { name: "Example Alpha" }));
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    await waitFor(() => expect(updates.at(-1)).toEqual({ monoId: "mono-created", removeProject: "proj-alpha" }));
    expect(updates.filter((u) => u.addProject === "proj-alpha")).toHaveLength(1);
    expect(updates.filter((u) => u.addProject === "proj-beta")).toHaveLength(2);
  });
});
