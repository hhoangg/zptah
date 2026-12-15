// The Mono tasks page (`mono.board` / `mono.boardUpdate`) against the real link wired to the mock desktop.
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { FIXTURE_HANDLERS } from "@monoptah/mock-desktop";
import { afterEach, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { MemoryPersistAdapter, registerPersistAdapter, type PersistAdapter } from "@/data";
import { resetLinkConnections } from "@/link";
import { clearLinkStores } from "@/link/store.ts";
import { resetSessionActivity } from "@/features/sessions/activityStore";
import { DESKTOP_ID, connectMockDesktop, seedWorkspace, type MockLinkOptions } from "@/features/sessions/dev/mockLink";
import { createQueryClient } from "@/lib/queryClient";
import { createAppRouter } from "@/router";
import { clearHooks } from "@/ui/hooks";
import { clearSlots } from "@/ui/slots";
import { LANES, laneOf } from "./MonoTasksScreen";

beforeAll(() => {
  window.matchMedia = ((query: string) => ({ matches: false, media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never;
  Element.prototype.scrollIntoView ??= () => {};
});

const original = { ...FIXTURE_HANDLERS };
const handlers = FIXTURE_HANDLERS as unknown as Record<string, (p: never, c: never) => unknown>;
let updates: Array<Record<string, unknown>>;
let previous: PersistAdapter;
const MONO = "mono-example";
const AT = 1_783_684_800_000;

function board(closedDone: boolean) {
  return {
    items: [
      { id: "t1", title: "PR #12 waiting for CI", state: "waiting", priority: "normal", waitingOn: "CI", checkAt: "2026-07-11T09:30", needsUser: false, notes: [], createdAt: AT, updatedAt: AT },
      { id: "t2", title: "Pick the database", state: "waiting", priority: "high", waitingOn: "user", needsUser: true, notes: [{ at: AT, by: "mono", body: "Postgres or SQLite?" }], createdAt: AT, updatedAt: AT },
      { id: "t3", title: "Write the docs", state: closedDone ? "done" : "todo", priority: "low", needsUser: false, notes: [], createdAt: AT, updatedAt: AT },
    ],
    open: closedDone ? 2 : 3,
    closed: closedDone ? 1 : 0,
  };
}

beforeEach(() => {
  localStorage.clear();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
  updates = [];
  let done = false;
  handlers["mono.board"] = () => board(done);
  handlers["mono.boardUpdate"] = (p: never) => {
    updates.push(p as Record<string, unknown>);
    if ((p as { action: string }).action === "done") done = true;
    return board(done);
  };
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

function mount(path: string, options: MockLinkOptions = {}) {
  connectMockDesktop({ ...options, seed: (desktop) => { seedWorkspace(desktop); options.seed?.(desktop); } });
  const queryClient = createQueryClient();
  const router = createAppRouter({ history: createMemoryHistory({ initialEntries: [`/d/${DESKTOP_ID}${path}`] }), queryClient });
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
}

describe("Mono tasks", () => {
  it("orders lanes with what waits for the user first", () => {
    const items = board(false).items as never[];
    expect(items.map((item) => LANES[laneOf(item)])).toEqual(["Waiting", "Waiting for your decision", "To do"]);
  });

  it("pins the item waiting for the user to the top and shows its note", async () => {
    mount(`/monos/${MONO}/profile/tasks`);
    expect(await screen.findByRole("heading", { level: 1, name: "Mono tasks" })).toBeInTheDocument();
    const first = await screen.findByTestId("mono-tasks-lane-0");
    expect(within(first).getByText("Pick the database")).toBeInTheDocument();
    expect(within(first).getByText("Mono: Postgres or SQLite?")).toBeInTheDocument();
    expect(screen.getByText(/check 2026-07-11 09:30/)).toBeInTheDocument();
  });

  it("marks an item done, changes priority and leaves a note for the Mono", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile/tasks`);
    const row = await screen.findByTestId("mono-task-t3");
    await user.click(within(row).getByRole("button", { name: /Priority: low/ }));
    await waitFor(() => expect(updates.at(-1)).toEqual({ monoId: MONO, id: "t3", action: "priority", priority: "normal" }));

    await user.click(within(screen.getByTestId("mono-task-t2")).getByRole("button", { name: "Add a note for the Mono" }));
    await user.type(screen.getByRole("textbox", { name: "Note for the Mono" }), "Use Postgres");
    await user.click(screen.getByRole("button", { name: "Add note" }));
    await waitFor(() => expect(updates.at(-1)).toEqual({ monoId: MONO, id: "t2", action: "note", body: "Use Postgres" }));

    await user.click(within(screen.getByTestId("mono-task-t3")).getByRole("button", { name: "Mark done" }));
    await waitFor(() => expect(updates.at(-1)).toEqual({ monoId: MONO, id: "t3", action: "done" }));
    // Closed items hide until asked for.
    await waitFor(() => expect(screen.queryByTestId("mono-task-t3")).toBeNull());
    await user.click(screen.getByRole("button", { name: "Show closed (1)" }));
    expect(await screen.findByTestId("mono-task-t3")).toBeInTheDocument();
  });

  it("asks before deleting a task, and cancelling deletes nothing", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile/tasks`);
    const row = await screen.findByTestId("mono-task-t3");
    await user.click(within(row).getByRole("button", { name: "Delete" }));
    expect(await screen.findByText("Delete this task?")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(updates).toEqual([]);
    await user.click(within(screen.getByTestId("mono-task-t3")).getByRole("button", { name: "Delete" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(updates.at(-1)).toEqual({ monoId: MONO, id: "t3", action: "delete" }));
  });

  it("counts every closed item, not just the ones sent", async () => {
    const user = userEvent.setup();
    handlers["mono.board"] = () => ({ ...board(true), closed: 120 });
    mount(`/monos/${MONO}/profile/tasks`);
    expect(await screen.findByRole("button", { name: "Show closed (120)" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Show closed (120)" }));
  });

  it("is read-only on a read-only device", async () => {
    mount(`/monos/${MONO}/profile/tasks`, { permission: "read" });
    expect(await screen.findByTestId("mono-task-t1")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Mark done" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Delete" })).toBeNull();
  });

  it("is linked from the profile", async () => {
    mount(`/monos/${MONO}/profile`);
    const link = await screen.findByTestId("mono-tasks-link");
    expect(link).toHaveAttribute("href", `/d/${DESKTOP_ID}/monos/${MONO}/profile/tasks`);
  });
});
