// The Chief's Machines page (read only) and its link from the profile, against the real link wired to the mock desktop.
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ChiefMachine } from "@monoptah/protocol";
import { IDBFactory } from "fake-indexeddb";
import { afterEach, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { MemoryPersistAdapter, registerPersistAdapter, type PersistAdapter } from "@/data";
import { resetLinkConnections } from "@/link";
import { clearLinkStores } from "@/link/store.ts";
import { resetSessionActivity } from "@/features/sessions/activityStore";
import { DESKTOP_ID, connectMockDesktop, seedWorkspace, type MockLinkOptions } from "@/features/sessions/dev/mockLink";
import { resetMonoSeen } from "@/features/sessions/monoSeen";
import { stubTranscriptLayout } from "@/features/transcript/layoutStub";
import { createQueryClient } from "@/lib/queryClient";
import { createAppRouter } from "@/router";
import { clearHooks } from "@/ui/hooks";
import { clearSlots } from "@/ui/slots";
import { reloadMonoPrefs } from "@/features/monos/monoPrefs";
import { reloadMonoAccents } from "@/features/monos/monoAccent";
import "@/features/monos/register";
import { ageText, stateChips } from "./machines";

beforeAll(() => {
  window.matchMedia = ((query: string) => ({ matches: false, media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never;
  stubTranscriptLayout();
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => {};
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
});

let previous: PersistAdapter;
beforeEach(() => {
  globalThis.indexedDB = new IDBFactory();
  localStorage.clear();
  reloadMonoPrefs();
  reloadMonoAccents();
  resetMonoSeen();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
});
afterEach(() => {
  resetLinkConnections();
  clearLinkStores();
  registerPersistAdapter(previous);
  resetSessionActivity();
  clearSlots();
  clearHooks();
  localStorage.clear();
});

function mount(path: string, options: MockLinkOptions = {}) {
  connectMockDesktop({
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
  return { router };
}

const HOUR = 3_600_000;
const machine = (patch: Partial<ChiefMachine> = {}): ChiefMachine => ({
  id: "exec-1",
  name: "Workstation",
  state: "connected",
  permission: "read",
  canCommand: false,
  lastSeenAgeMs: 4000,
  snapshotAgeMs: 3 * 60_000,
  monos: [{ monoId: "m-build", name: "Build", status: "idle", projects: [{ id: "p1", name: "api" }, { id: "p2", name: "web" }], canCommand: false }],
  rows: [{ sessionId: 7, title: "Fix the parser", project: "api", branch: "main", busy: true, updatedAt: Date.now() - 5 * 60_000, owners: ["m-build"] }],
  rowsAgeMs: 60_000,
  rowsCut: false,
  ...patch,
});

const withMachines = (machines: ChiefMachine[]): MockLinkOptions => ({ seed: (desktop) => (desktop.world.chief.machines = machines) });

describe("Machines text helpers", () => {
  it("words an age without presenting it as live", () => {
    expect(ageText(10_000)).toBe("just now");
    expect(ageText(3 * 60_000)).toBe("3 min ago");
    expect(ageText(2 * HOUR)).toBe("2 h ago");
    expect(ageText(3 * 24 * HOUR)).toBe("3 d ago");
    expect(ageText(-5)).toBe("just now");
  });

  it("gives every state a chip and reads an unknown state as Offline", () => {
    expect(stateChips(machine()).map((chip) => chip.label)).toEqual(["Connected", "Read only"]);
    expect(stateChips(machine({ permission: "control", canCommand: true })).map((chip) => chip.label)).toEqual(["Connected", "Can command"]);
    expect(stateChips(machine({ state: "offline" })).map((chip) => chip.label)).toEqual(["Offline"]);
    expect(stateChips(machine({ state: "off" })).map((chip) => chip.label)).toEqual(["Offline"]);
    expect(stateChips(machine({ state: "pending" })).map((chip) => chip.label)).toEqual(["Pending"]);
    expect(stateChips(machine({ state: "revoked" })).map((chip) => chip.label)).toEqual(["Revoked"]);
    expect(stateChips(machine({ state: "from-the-future" })).map((chip) => chip.label)).toEqual(["Offline"]);
  });
});

describe("Machines page", () => {
  it("lists a machine with its state, Monos, projects and last known sessions", async () => {
    mount("/monos/chief/machines", withMachines([machine()]));
    const card = await screen.findByTestId("machine");
    expect(within(card).getByRole("heading", { level: 2, name: "Workstation" })).toBeInTheDocument();
    expect(within(card).getAllByTestId("machine-chip").map((chip) => chip.textContent)).toEqual(["Connected", "Read only"]);
    expect(within(card).getByTestId("machine-snapshot-age")).toHaveTextContent("Monos as of 3 min ago");
    expect(within(card).getByTestId("machine-rows-age")).toHaveTextContent("Sessions as of 1 min ago");
    const mono = within(card).getByTestId("machine-mono");
    expect(mono).toHaveTextContent("Build");
    expect(mono).toHaveTextContent("api, web");
    const row = within(card).getByTestId("machine-row");
    expect(row).toHaveTextContent("Fix the parser");
    expect(row).toHaveTextContent("api · main");
    expect(row).toHaveTextContent("Busy");
    expect(row).toHaveTextContent("5 min ago");
    expect(screen.getByTestId("machines-note")).toHaveTextContent("Commands to other machines are confirmed on the primary desktop.");
    expect(within(card).queryByTestId("machine-stale")).toBeNull();
  });

  it("shows a spinner first and then the list", async () => {
    mount("/monos/chief/machines", withMachines([machine()]));
    expect(await screen.findByTestId("chief-machines")).toBeInTheDocument();
    expect(await screen.findByTestId("machine")).toBeInTheDocument();
  });

  it("says when no other machine is linked", async () => {
    mount("/monos/chief/machines", withMachines([]));
    expect(await screen.findByTestId("machines-empty")).toHaveTextContent("No other machines linked");
    expect(screen.queryByTestId("machine")).toBeNull();
    expect(screen.queryByTestId("machines-note")).toBeNull();
  });

  it("shows an offline machine with the age of what is known, never as live", async () => {
    const offline = machine({ state: "offline", reason: "The connection to the relay was lost", snapshotAgeMs: 3 * HOUR, rowsAgeMs: 3 * HOUR, lastSeenAgeMs: 3 * HOUR });
    mount("/monos/chief/machines", withMachines([offline]));
    const card = await screen.findByTestId("machine");
    expect(within(card).getAllByTestId("machine-chip").map((chip) => chip.textContent)).toEqual(["Offline"]);
    expect(within(card).queryByText("Connected")).toBeNull();
    expect(within(card).getByTestId("machine-stale")).toHaveTextContent("Not connected now");
    expect(within(card).getByTestId("machine-reason")).toHaveTextContent("The connection to the relay was lost");
    expect(within(card).getByTestId("machine-snapshot-age")).toHaveTextContent("Monos as of 3 h ago");
    expect(within(card).getByTestId("machine-rows-age")).toHaveTextContent("Sessions as of 3 h ago");
    expect(card).toHaveTextContent("Last seen 3 h ago");
  });

  it("shows pending and revoked machines with their chips", async () => {
    mount(
      "/monos/chief/machines",
      withMachines([machine({ id: "a", name: "Alpha", state: "pending", snapshotAgeMs: undefined, rowsAgeMs: undefined, monos: [], rows: [] }), machine({ id: "b", name: "Beta", state: "revoked" })]),
    );
    const cards = await screen.findAllByTestId("machine");
    expect(within(cards[0]!).getByTestId("machine-chip")).toHaveTextContent("Pending");
    expect(within(cards[0]!).getByTestId("machine-snapshot-age")).toHaveTextContent("No roster yet");
    expect(within(cards[0]!).getByTestId("machine-rows-age")).toHaveTextContent("No sessions read yet");
    expect(within(cards[1]!).getByTestId("machine-chip")).toHaveTextContent("Revoked");
  });

  it("tells an older desktop apart and shows nothing else", async () => {
    mount("/monos/chief/machines", { seed: (desktop) => (desktop.world.chief.supported = false) });
    expect(await screen.findByText("This desktop does not list other machines yet")).toBeInTheDocument();
    expect(screen.queryByTestId("machine")).toBeNull();
    expect(screen.queryByTestId("machines-empty")).toBeNull();
    expect(screen.queryByTestId("machines-note")).toBeNull();
  });

  it("says when the Chief is off on the desktop", async () => {
    mount("/monos/chief/machines", { seed: (desktop) => (desktop.world.chief.enabled = false) });
    expect(await screen.findByText("The Chief is off on the desktop.")).toBeInTheDocument();
    expect(screen.queryByTestId("machine")).toBeNull();
  });

  it("renders text from another machine as plain text", async () => {
    const hostile = "<img src=x onerror=alert(1)> **bold** [link](https://example.com)";
    mount(
      "/monos/chief/machines",
      withMachines([
        machine({
          name: hostile,
          reason: "<script>alert(1)</script>",
          monos: [{ monoId: "m1", name: "<b>Mono</b>", status: "<i>idle</i>", projects: [{ id: "p1", name: "<u>proj</u>" }], canCommand: false }],
          rows: [{ sessionId: 1, title: "<h1>Title</h1>", project: "<em>p</em>", branch: "<br>", busy: false, updatedAt: Date.now(), owners: [] }],
        }),
      ]),
    );
    const card = await screen.findByTestId("machine");
    expect(card).toHaveTextContent(hostile);
    expect(card).toHaveTextContent("<b>Mono</b>");
    expect(card).toHaveTextContent("<h1>Title</h1>");
    const page = card;
    expect(page.querySelector("img, script, b, i, u, em, br, strong, h1")).toBeNull();
    expect(within(page).queryByRole("link", { name: "link" })).toBeNull();
  });

  it("has nothing that changes anything", async () => {
    mount("/monos/chief/machines", withMachines([machine({ permission: "control", canCommand: true })]));
    await screen.findByTestId("machine");
    const page = screen.getByTestId("chief-machines");
    expect(within(page).getAllByRole("button").map((button) => button.getAttribute("aria-label"))).toEqual(["Refresh"]);
    expect(within(page).queryByRole("textbox")).toBeNull();
    expect(within(page).queryByRole("checkbox")).toBeNull();
    expect(within(page).queryByRole("switch")).toBeNull();
    expect(within(page).queryByRole("combobox")).toBeNull();
    expect(within(page).queryByText(/^(send|confirm|cancel|edit|revoke|unlink)$/i)).toBeNull();
  });
});

describe("Link from the Chief profile", () => {
  it("opens the Machines page when the desktop supports it", async () => {
    const { router } = mount("/monos/chief/profile", withMachines([machine()]));
    const link = await screen.findByTestId("chief-machines-link");
    expect(link).toHaveAttribute("href", `/d/${DESKTOP_ID}/monos/chief/machines`);
    await userEvent.setup().click(link);
    expect(await screen.findByTestId("machine")).toBeInTheDocument();
    expect(router.state.location.pathname).toBe(`/d/${DESKTOP_ID}/monos/chief/machines`);
  });

  it("has no link on an older desktop", async () => {
    mount("/monos/chief/profile", { seed: (desktop) => (desktop.world.chief.supported = false) });
    expect(await screen.findByTestId("chief-harness")).toBeInTheDocument();
    expect(screen.queryByTestId("chief-machines-link")).toBeNull();
  });
});
