// The Vault page (VaultScreen.tsx) against the real link wired to the mock desktop, whose vault starts with one example
// entry. The passkey ticket request is mocked: Reveal, Delete and a change of site or value ask for one; nothing else does.
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { FIXTURE_HANDLERS, MOCK_VAULT_ENTRY_NAME, MOCK_VAULT_VALUE } from "@monoptah/mock-desktop";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { MemoryPersistAdapter, registerPersistAdapter, type PersistAdapter } from "@/data";
import { ReauthCancelledError } from "@/features/accounts/queries";
import { resetSessionActivity } from "@/features/sessions/activityStore";
import { DESKTOP_ID, connectMockDesktop, seedWorkspace, type MockLinkOptions } from "@/features/sessions/dev/mockLink";
import { stubTranscriptLayout } from "@/features/transcript/layoutStub";
import { resetLinkConnections } from "@/link";
import { clearLinkStores } from "@/link/store.ts";
import { createQueryClient } from "@/lib/queryClient";
import { createAppRouter } from "@/router";
import { clearHooks } from "@/ui/hooks";
import { clearSlots } from "@/ui/slots";
import { VAULT_INTRO, VAULT_READ_ONLY_NOTE } from "./VaultScreen";
import type * as DesktopsApi from "@/features/desktops/api";

const api = vi.hoisted(() => ({ requestVaultTicket: vi.fn() }));
vi.mock("@/features/desktops/api", async (importOriginal) => ({ ...(await importOriginal<typeof DesktopsApi>()), requestVaultTicket: api.requestVaultTicket }));
vi.mock("@/features/desktops/thisDevice", () => ({ useThisDevice: () => ({ deviceId: "device-1", fingerprint: "f" }) }));

beforeAll(() => {
  window.matchMedia = ((query: string) => ({ matches: false, media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never;
  stubTranscriptLayout();
  window.scrollTo = vi.fn() as never;
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => {};
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
});

const original = { ...FIXTURE_HANDLERS };
const handlers = FIXTURE_HANDLERS as unknown as Record<string, (p: never, c: never) => unknown>;
let previous: PersistAdapter;
let calls: Array<{ method: string; params: Record<string, unknown> }>;

function spy(method: string) {
  const real = handlers[method]!;
  handlers[method] = ((p: Record<string, unknown>, c: never) => {
    calls.push({ method, params: p });
    return real(p as never, c);
  }) as never;
}
const called = (method: string) => calls.filter((call) => call.method === method);

beforeEach(() => {
  localStorage.clear();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
  calls = [];
  for (const method of ["vault.add", "vault.update", "vault.remove", "vault.reveal"]) spy(method);
  api.requestVaultTicket.mockReset().mockResolvedValue("ticket-1");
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

function mount(options: MockLinkOptions = {}) {
  connectMockDesktop({ ...options, seed: (desktop) => seedWorkspace(desktop) });
  const queryClient = createQueryClient();
  const router = createAppRouter({ history: createMemoryHistory({ initialEntries: [`/d/${DESKTOP_ID}/vault`] }), queryClient });
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
}

const entryRow = async (name: string) => {
  const list = await screen.findByRole("list", { name: "Vault entries" });
  const text = await within(list).findByText(name);
  return text.closest("li") as HTMLElement;
};

describe("the Vault page", () => {
  it("lists the entries with their values hidden", async () => {
    mount();
    expect(await screen.findByText(VAULT_INTRO)).toBeInTheDocument();
    const row = await entryRow(MOCK_VAULT_ENTRY_NAME);
    expect(within(row).getByText(/example-user/)).toBeInTheDocument();
    expect(screen.queryByText(MOCK_VAULT_VALUE)).toBeNull();
    expect(screen.queryByTestId("vault-revealed")).toBeNull();
    expect(called("vault.reveal")).toHaveLength(0);
  });

  it("adds an entry with vault.add", async () => {
    mount();
    fireEvent.click(await screen.findByRole("button", { name: "Add an entry" }));
    const form = screen.getByRole("form", { name: "Add an entry" });
    fireEvent.change(within(form).getByLabelText("Name"), { target: { value: "Staging login" } });
    fireEvent.change(within(form).getByLabelText("Value"), { target: { value: "fake-vault-value-456" } });
    fireEvent.change(within(form).getByLabelText("Username (optional)"), { target: { value: "tester" } });
    fireEvent.click(within(form).getByRole("button", { name: "Add" }));
    await waitFor(() => expect(called("vault.add")).toHaveLength(1));
    expect(called("vault.add")[0]?.params).toEqual({ name: "Staging login", value: "fake-vault-value-456", username: "tester" });
    expect(await entryRow("Staging login")).toBeInTheDocument();
    expect(screen.queryByText("fake-vault-value-456")).toBeNull();
    expect(api.requestVaultTicket).not.toHaveBeenCalled();
  });

  it("reveals a value only after a passkey ticket, and hides it again", async () => {
    mount();
    const row = await entryRow(MOCK_VAULT_ENTRY_NAME);
    fireEvent.click(within(row).getByRole("button", { name: `Reveal ${MOCK_VAULT_ENTRY_NAME}` }));
    expect(await within(row).findByText(MOCK_VAULT_VALUE)).toBeInTheDocument();
    expect(api.requestVaultTicket).toHaveBeenCalledWith(DESKTOP_ID, "device-1");
    expect(called("vault.reveal")[0]?.params).toMatchObject({ ticket: "ticket-1" });
    fireEvent.click(within(row).getByRole("button", { name: `Hide ${MOCK_VAULT_ENTRY_NAME}` }));
    expect(within(row).queryByText(MOCK_VAULT_VALUE)).toBeNull();
  });

  it("reveals nothing when the passkey prompt is cancelled, and says so", async () => {
    api.requestVaultTicket.mockRejectedValue(new ReauthCancelledError());
    mount();
    const row = await entryRow(MOCK_VAULT_ENTRY_NAME);
    fireEvent.click(within(row).getByRole("button", { name: `Reveal ${MOCK_VAULT_ENTRY_NAME}` }));
    expect(await screen.findByText(/Passkey confirmation was cancelled/)).toBeInTheDocument();
    expect(called("vault.reveal")).toHaveLength(0);
    expect(screen.queryByText(MOCK_VAULT_VALUE)).toBeNull();
  });

  it("edits an entry without sending an unchanged value", async () => {
    mount();
    const row = await entryRow(MOCK_VAULT_ENTRY_NAME);
    fireEvent.click(within(row).getByRole("button", { name: `Edit ${MOCK_VAULT_ENTRY_NAME}` }));
    const form = screen.getByRole("form", { name: `Edit ${MOCK_VAULT_ENTRY_NAME}` });
    fireEvent.change(within(form).getByLabelText("Note (optional)"), { target: { value: "For the release Mono" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(called("vault.update")).toHaveLength(1));
    const params = called("vault.update")[0]?.params ?? {};
    expect(params).toMatchObject({ note: "For the release Mono" });
    expect(params).not.toHaveProperty("value");
    expect(params).not.toHaveProperty("ticket");
    expect(api.requestVaultTicket).not.toHaveBeenCalled();
  });

  it("asks for a passkey before changing an entry's site", async () => {
    mount();
    const row = await entryRow(MOCK_VAULT_ENTRY_NAME);
    fireEvent.click(within(row).getByRole("button", { name: `Edit ${MOCK_VAULT_ENTRY_NAME}` }));
    const form = screen.getByRole("form", { name: `Edit ${MOCK_VAULT_ENTRY_NAME}` });
    expect(within(form).getByText(/Without a site, no Mono can type it/)).toBeInTheDocument();
    expect(within(form).getByText(/Every Mono can read the note/)).toBeInTheDocument();
    fireEvent.change(within(form).getByLabelText("Site (optional)"), { target: { value: "https://shop.example" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(called("vault.update")).toHaveLength(1));
    expect(api.requestVaultTicket).toHaveBeenCalledWith(DESKTOP_ID, "device-1");
    expect(called("vault.update")[0]?.params).toMatchObject({ origin: "https://shop.example", ticket: "ticket-1" });
  });

  it("deletes an entry only after the confirmation", async () => {
    mount();
    const row = await entryRow(MOCK_VAULT_ENTRY_NAME);
    fireEvent.click(within(row).getByRole("button", { name: `Delete ${MOCK_VAULT_ENTRY_NAME}` }));
    expect(called("vault.remove")).toHaveLength(0);
    fireEvent.click(await screen.findByRole("button", { name: "Delete" }));
    await waitFor(() => expect(called("vault.remove")).toHaveLength(1));
    expect(called("vault.remove")[0]?.params).toMatchObject({ ticket: "ticket-1" });
    expect(await screen.findByText("The vault is empty.")).toBeInTheDocument();
  });

  it("is not offered to a read-only device", async () => {
    mount({ permission: "read" });
    expect(await screen.findByText(VAULT_READ_ONLY_NOTE)).toBeInTheDocument();
    expect(screen.queryByRole("list", { name: "Vault entries" })).toBeNull();
  });
});
