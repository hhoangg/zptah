// A Mono's browser settings from the web (MonoBrowserSetup.tsx), against the real link wired to the mock desktop.
// The passkey ticket request is mocked: a raise asks for one, a lowering never does, Full auto only after the warning.
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { FIXTURE_HANDLERS, FixtureError } from "@monoptah/mock-desktop";
import { KNOWN_CAPABILITIES } from "@monoptah/protocol";
import { IDBFactory } from "fake-indexeddb";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { MemoryPersistAdapter, registerPersistAdapter, type PersistAdapter } from "@/data";
import { ReauthCancelledError } from "@/features/accounts/queries";
import { resetLinkConnections } from "@/link";
import { clearLinkStores } from "@/link/store.ts";
import { resetSessionActivity } from "@/features/sessions/activityStore";
import { DESKTOP_ID, connectMockDesktop, seedWorkspace, type MockLinkOptions } from "@/features/sessions/dev/mockLink";
import { resetMonoSeen } from "@/features/sessions/monoSeen";
import { createQueryClient } from "@/lib/queryClient";
import { createAppRouter } from "@/router";
import { clearHooks } from "@/ui/hooks";
import { clearSlots } from "@/ui/slots";
import { originOf, raises, SETUP_OFF_NOTE } from "./MonoBrowserSetup";
import { reloadMonoAccents } from "./monoAccent";
import { reloadMonoPrefs } from "./monoPrefs";
import type * as DesktopsApi from "@/features/desktops/api";
import "./register";

const api = vi.hoisted(() => ({ requestMonoBrowserTicket: vi.fn() }));
vi.mock("@/features/desktops/api", async (importOriginal) => ({ ...(await importOriginal<typeof DesktopsApi>()), requestMonoBrowserTicket: api.requestMonoBrowserTicket }));
vi.mock("@/features/desktops/thisDevice", () => ({ useThisDevice: () => ({ deviceId: "device-1", fingerprint: "f" }) }));

beforeAll(() => {
  window.matchMedia = ((query: string) => ({ matches: false, media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never;
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => {};
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
});

const MONO = "mono-example";
const WARNING = "Text on a web page can trick a Mono into acting (prompt injection). Use it only with a browser profile kept for this Mono.";
const original = { ...FIXTURE_HANDLERS };
const handlers = FIXTURE_HANDLERS as unknown as Record<string, (p: never, c: never) => unknown>;
let updates: Array<Record<string, unknown>>;
let previous: PersistAdapter;

type Setting = { enabled: boolean; profileId: string; profileName: string; allowedProfileIds?: string[]; trust: "read-only" | "act" | "full-auto"; blockedOrigins: string[]; allowedOrigins: string[] };
let setting: Setting;
let setupAllowed: boolean;
let profiles: Array<{ id: string; name: string }>;
const answer = () => ({ monoId: MONO, setting, profiles, setupAllowed, levels: [], fullAutoWarning: WARNING });

beforeEach(() => {
  globalThis.indexedDB = new IDBFactory();
  localStorage.clear();
  reloadMonoPrefs();
  reloadMonoAccents();
  resetMonoSeen();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
  updates = [];
  setting = { enabled: false, profileId: "", profileName: "", trust: "read-only", blockedOrigins: [], allowedOrigins: [] };
  setupAllowed = true;
  profiles = [{ id: "p-mono", name: "Mono profile" }];
  api.requestMonoBrowserTicket.mockReset().mockResolvedValue("ticket-1");
  handlers["mono.browserSettings"] = () => answer();
  handlers["mono.browserUpdate"] = ((p: Record<string, unknown>) => {
    updates.push(p);
    if (p.enabled !== undefined) setting = { ...setting, enabled: p.enabled as boolean };
    if (p.trust !== undefined) setting = { ...setting, trust: p.trust as Setting["trust"] };
    if (p.profileId !== undefined) setting = { ...setting, profileId: p.profileId as string, profileName: "Mono profile" };
    if (Array.isArray(p.allowedProfileIds)) setting = { ...setting, allowedProfileIds: p.allowedProfileIds as string[] };
    if (Array.isArray(p.addBlocked)) setting = { ...setting, blockedOrigins: [...setting.blockedOrigins, ...(p.addBlocked as string[])] };
    return answer();
  }) as never;
});
afterEach(() => {
  Object.assign(FIXTURE_HANDLERS, original);
  resetLinkConnections();
  clearLinkStores();
  registerPersistAdapter(previous);
  resetSessionActivity();
  clearSlots();
  clearHooks();
  localStorage.clear();
});

function mount(options: MockLinkOptions = {}, path = `/monos/${MONO}/profile/edit`) {
  connectMockDesktop({ ...options, seed: (desktop) => seedWorkspace(desktop) });
  const queryClient = createQueryClient();
  const router = createAppRouter({ history: createMemoryHistory({ initialEntries: [`/d/${DESKTOP_ID}${path}`] }), queryClient });
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return { router };
}

describe("raises", () => {
  const off: Setting = { enabled: false, profileId: "", profileName: "", trust: "act", blockedOrigins: ["https://bank.example"], allowedOrigins: ["https://a.example"] };
  it("matches the desktop's rule", () => {
    expect(raises(off, { enabled: true })).toBe(true);
    expect(raises(off, { profileId: "p" })).toBe(true);
    expect(raises(off, { trust: "full-auto" })).toBe(true);
    expect(raises(off, { removeBlocked: ["https://bank.example"] })).toBe(true);
    expect(raises(off, { addAllowed: ["https://b.example"] })).toBe(true);
    expect(raises(off, { removeAllowed: ["https://a.example"] })).toBe(true);
    expect(raises(off, { enabled: false })).toBe(false);
    expect(raises(off, { trust: "read-only" })).toBe(false);
    expect(raises(off, { addBlocked: ["https://x.example"] })).toBe(false);
    // The first allowed site narrows an open list, so it is a lowering.
    expect(raises({ ...off, allowedOrigins: [] }, { addAllowed: ["https://a.example"] })).toBe(false);
    expect(raises({ ...off, allowedOrigins: [] }, { removeAllowed: ["https://a.example"] })).toBe(false);
  });
  it("normalizes typed sites and refuses wildcards", () => {
    expect(originOf("example.com/path")).toBe("https://example.com");
    expect(originOf("*.example.com")).toBeNull();
    expect(originOf("ftp://example.com")).toBeNull();
  });
});

describe("Browser in Edit Mono", () => {
  it("is hidden when the desktop does not offer it", async () => {
    mount({ capabilities: KNOWN_CAPABILITIES.filter((name) => name !== "monoBrowser" && name !== "monoBrowserSetup") });
    await screen.findByTestId("mono-edit");
    await screen.findByLabelText("Name");
    expect(screen.queryByTestId("mono-browser-setup")).toBeNull();
    expect(screen.queryByRole("heading", { name: "Browser" })).toBeNull();
  });

  it("renders exactly one Browser section when the controls are offered", async () => {
    mount();
    await screen.findByTestId("mono-browser-setup");
    expect(screen.getAllByRole("heading", { name: "Browser" })).toHaveLength(1);
  });

  it("with the computer's toggle off, shows the note, cannot turn it on, and still lowers without a passkey", async () => {
    setupAllowed = false;
    setting = { ...setting, enabled: true, profileId: "p-mono", profileName: "Mono profile", trust: "act" };
    mount({ capabilities: KNOWN_CAPABILITIES.filter((name) => name !== "monoBrowserSetup") });
    const section = await screen.findByTestId("mono-browser-setup");
    expect(screen.getAllByRole("heading", { name: "Browser" })).toHaveLength(1);
    expect(within(section).getByText(SETUP_OFF_NOTE)).toBeInTheDocument();
    expect(within(section).getByRole("radio", { name: /Full auto/ })).toBeDisabled();
    fireEvent.click(within(section).getByRole("radio", { name: /Read only/ }));
    await waitFor(() => expect(updates).toEqual([{ monoId: MONO, trust: "read-only" }]));
    fireEvent.click(within(section).getByRole("switch", { name: "Use the browser" }));
    await waitFor(() => expect(updates[1]).toEqual({ monoId: MONO, enabled: false }));
    await waitFor(() => expect(within(section).getByRole("switch", { name: "Use the browser" })).toBeDisabled());
    expect(api.requestMonoBrowserTicket).not.toHaveBeenCalled();
  });

  it("asks for a passkey ticket before turning the browser on", async () => {
    mount();
    const section = await screen.findByTestId("mono-browser-setup");
    expect(within(section).queryByText(SETUP_OFF_NOTE)).toBeNull();
    fireEvent.click(within(section).getByRole("switch", { name: "Use the browser" }));
    await waitFor(() => expect(updates).toHaveLength(1));
    expect(api.requestMonoBrowserTicket).toHaveBeenCalledWith(DESKTOP_ID, "device-1", MONO);
    expect(updates[0]).toEqual({ monoId: MONO, enabled: true, ticket: "ticket-1" });
  });

  it("shows the desktop's Full auto warning before asking for the ticket", async () => {
    setting = { ...setting, enabled: true, profileId: "p-mono", trust: "act" };
    mount();
    const section = await screen.findByTestId("mono-browser-setup");
    fireEvent.click(within(section).getByRole("radio", { name: /Full auto/ }));
    const dialog = await screen.findByRole("alertdialog").catch(() => screen.findByRole("dialog"));
    expect(within(dialog).getByText(WARNING)).toBeInTheDocument();
    expect(api.requestMonoBrowserTicket).not.toHaveBeenCalled();
    fireEvent.click(within(dialog).getByRole("button", { name: "Turn on Full auto" }));
    await waitFor(() => expect(updates).toHaveLength(1));
    expect(updates[0]).toEqual({ monoId: MONO, trust: "full-auto", confirmFullAuto: true, ticket: "ticket-1" });
  });

  it("sends nothing when the passkey prompt is cancelled, and says so", async () => {
    api.requestMonoBrowserTicket.mockRejectedValue(new ReauthCancelledError());
    mount();
    const section = await screen.findByTestId("mono-browser-setup");
    fireEvent.click(within(section).getByRole("switch", { name: "Use the browser" }));
    expect(await within(section).findByText(/Passkey confirmation was cancelled/)).toBeInTheDocument();
    expect(updates).toHaveLength(0);
  });

  it("shows the desktop's refusal", async () => {
    handlers["mono.browserUpdate"] = (() => {
      throw new FixtureError("Turned off on the desktop", "disabled");
    }) as never;
    mount();
    const section = await screen.findByTestId("mono-browser-setup");
    fireEvent.click(within(section).getByRole("switch", { name: "Use the browser" }));
    expect(await within(section).findByText(SETUP_OFF_NOTE)).toBeInTheDocument();
  });
});

describe("Use the browser in New Mono", () => {
  it("after Create, chooses a profile and turns the browser on with a passkey, then opens the chat", async () => {
    const user = userEvent.setup();
    const { router } = mount({}, "/monos");
    await user.click(await screen.findByRole("button", { name: "New Mono" }));
    const dialog = await screen.findByTestId("create-mono");
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "Scout");
    await user.click(within(dialog).getByRole("checkbox", { name: "Use the browser" }));
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    const step = await screen.findByTestId("mono-browser-enable");
    expect(api.requestMonoBrowserTicket).not.toHaveBeenCalled();
    await user.selectOptions(within(step).getByRole("combobox", { name: "Browser profile" }), "p-mono");
    await user.click(within(step).getByRole("button", { name: "Turn on the browser" }));
    await waitFor(() => expect(router.state.location.pathname).toBe(`/d/${DESKTOP_ID}/monos/mono-created`));
    expect(api.requestMonoBrowserTicket).toHaveBeenCalledWith(DESKTOP_ID, "device-1", "mono-created");
    expect(updates).toEqual([{ monoId: "mono-created", enabled: true, profileId: "p-mono", ticket: "ticket-1" }]);
  });

  it("is not offered while the computer does not allow browser setup from the web", async () => {
    const user = userEvent.setup();
    mount({ capabilities: KNOWN_CAPABILITIES.filter((name) => name !== "monoBrowserSetup") }, "/monos");
    await user.click(await screen.findByRole("button", { name: "New Mono" }));
    const dialog = await screen.findByTestId("create-mono");
    expect(within(dialog).queryByRole("checkbox", { name: "Use the browser" })).toBeNull();
  });
});

describe("Full access for a Mono from the web", () => {
  let configures: Array<Record<string, unknown>>;
  beforeEach(() => {
    configures = [];
    const configure = handlers["session.configure"]!;
    handlers["session.configure"] = ((p: Record<string, unknown>, c: never) => {
      configures.push(p);
      return configure(p as never, c);
    }) as never;
  });

  it("is offered with no desktop setting, warns, asks for the passkey, then sends it for this Mono only", async () => {
    const user = userEvent.setup();
    mount();
    await user.click(await screen.findByRole("button", { name: /^Access: / }));
    const menu = await screen.findByRole("menu");
    expect(within(menu).queryByText("Full access can be set on the computer.")).toBeNull();
    await user.click(within(menu).getByRole("menuitemradio", { name: /Full access/ }));
    const dialog = await screen.findByRole("dialog", { name: "Turn on Full access?" });
    expect(within(dialog).getByText(/prompt injection/)).toBeInTheDocument();
    // Nothing is asked or sent before the warning is confirmed.
    expect(api.requestMonoBrowserTicket).not.toHaveBeenCalled();
    expect(configures).toHaveLength(0);
    await user.click(within(dialog).getByRole("button", { name: "Turn on Full access" }));
    await waitFor(() => expect(configures).toHaveLength(1));
    expect(api.requestMonoBrowserTicket).toHaveBeenCalledWith(DESKTOP_ID, "device-1", MONO);
    expect(configures[0]).toEqual({ conversationId: `mono:${MONO}`, runtimeMode: "full-access", confirmFullAccess: true, ticket: "ticket-1" });
  });

  it("is offered in the model sheet's access menu too, not the 'set on the computer' note", async () => {
    const user = userEvent.setup();
    mount();
    await user.click(await screen.findByRole("button", { name: /^Model: / }));
    await user.click(await screen.findByRole("button", { name: /^Options for / }));
    const sheet = await screen.findByRole("dialog");
    await user.click(within(sheet).getByRole("button", { name: /^Access: / }));
    const menu = await screen.findByRole("menu");
    expect(within(menu).queryByText("Full access can be set on the computer.")).toBeNull();
    await user.click(within(menu).getByRole("menuitemradio", { name: /Full access/ }));
    const dialog = await screen.findByRole("dialog", { name: "Turn on Full access?" });
    await user.click(within(dialog).getByRole("button", { name: "Turn on Full access" }));
    await waitFor(() => expect(configures).toHaveLength(1));
    expect(configures[0]).toEqual({ conversationId: `mono:${MONO}`, runtimeMode: "full-access", confirmFullAccess: true, ticket: "ticket-1" });
  });

  it("sends nothing when the passkey is cancelled", async () => {
    api.requestMonoBrowserTicket.mockRejectedValue(new ReauthCancelledError());
    const user = userEvent.setup();
    mount();
    await user.click(await screen.findByRole("button", { name: /^Access: / }));
    await user.click(within(await screen.findByRole("menu")).getByRole("menuitemradio", { name: /Full access/ }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Turn on Full access" }));
    expect(await screen.findByText(/Passkey confirmation was cancelled/)).toBeInTheDocument();
    expect(configures).toHaveLength(0);
  });

  it("lets the browser be turned on and Full auto chosen without a desktop setting", async () => {
    const user = userEvent.setup();
    mount();
    const section = await screen.findByTestId("mono-browser-setup");
    expect(within(section).queryByText(SETUP_OFF_NOTE)).toBeNull();
    expect(within(section).getByRole("switch", { name: "Use the browser" })).toBeEnabled();
    expect(within(section).getByRole("radio", { name: /Full auto/ })).toBeEnabled();
    await user.click(within(section).getByRole("switch", { name: "Use the browser" }));
    await waitFor(() => expect(updates).toHaveLength(1));
    expect(updates[0]).toEqual({ monoId: MONO, enabled: true, ticket: "ticket-1" });
  });
});

describe("several browser profiles", () => {
  const two: Setting = { enabled: true, profileId: "p-mono", profileName: "Mono profile", allowedProfileIds: ["p-mono"], trust: "read-only", blockedOrigins: [], allowedOrigins: [] };
  beforeEach(() => {
    profiles = [
      { id: "p-mono", name: "Mono profile" },
      { id: "p-two", name: "Second account" },
    ];
    setting = { ...two };
  });

  it("asks for a passkey to allow another, not to take one off", () => {
    expect(raises(two, { allowedProfileIds: ["p-mono", "p-two"] })).toBe(true);
    expect(raises({ ...two, allowedProfileIds: ["p-mono", "p-two"] }, { allowedProfileIds: ["p-mono"] })).toBe(false);
    expect(raises({ ...two, allowedProfileIds: ["p-mono", "p-two"] }, { profileId: "p-two" })).toBe(true);
    expect(raises({ ...two, allowedProfileIds: ["p-mono", "p-two"] }, { allowedProfileIds: ["p-two"] })).toBe(true);
  });

  it("ticks a second profile with a ticket and keeps the last one ticked", async () => {
    mount();
    const list = await screen.findByRole("list", { name: "Browser profiles" });
    expect(within(list).getByRole("checkbox", { name: "Mono profile" })).toBeDisabled();
    expect(within(list).getByText("Default")).toBeInTheDocument();
    await userEvent.click(within(list).getByRole("checkbox", { name: "Second account" }));
    await waitFor(() => expect(updates).toEqual([{ monoId: MONO, allowedProfileIds: ["p-mono", "p-two"], ticket: "ticket-1" }]));
    await userEvent.click(await screen.findByRole("button", { name: "Make Second account the default" }));
    await waitFor(() => expect(updates[1]).toEqual({ monoId: MONO, profileId: "p-two", ticket: "ticket-1" }));
  });

  it("keeps the last profile ticked while the browser is off too, so no empty list is ever sent", async () => {
    setting = { ...two, enabled: false };
    mount();
    const list = await screen.findByRole("list", { name: "Browser profiles" });
    // Nothing is being sent: the other box is usable, and the last one is still locked.
    expect(within(list).getByRole("checkbox", { name: "Second account" })).toBeEnabled();
    const last = within(list).getByRole("checkbox", { name: "Mono profile" });
    expect(last).toBeDisabled();
    await userEvent.click(last);
    expect(updates).toEqual([]);
  });

  it("keeps the single choice on a desktop that sends no list", async () => {
    setting = { ...two, allowedProfileIds: undefined };
    mount();
    expect(await screen.findByRole("combobox", { name: "Browser profile" })).toBeInTheDocument();
    expect(screen.queryByRole("checkbox", { name: "Second account" })).not.toBeInTheDocument();
  });
});
