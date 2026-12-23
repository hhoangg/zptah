// The action log page (`mono.actionLog`) against the real link wired to the mock desktop.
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
import { metaLine } from "./MonoActionLogScreen";

beforeAll(() => {
  window.matchMedia = ((query: string) => ({ matches: false, media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never;
  Element.prototype.scrollIntoView ??= () => {};
});

const original = { ...FIXTURE_HANDLERS };
const handlers = FIXTURE_HANDLERS as unknown as Record<string, (p: never, c: never) => unknown>;
let reads: Array<Record<string, unknown>>;
let previous: PersistAdapter;
const MONO = "mono-example";
const AT = 1_783_684_800_000;

const ENTRIES = [
  { seq: 3, at: AT, action: "terminals.send", class: "terminals", classLabel: "Terminals", level: "observe", levelLabel: "Observe", outcome: "refused", outcomeLabel: "Refused", what: "type into a terminal: npm test", result: "Terminals are set to Observe" },
  {
    seq: 2,
    at: AT - 60_000,
    action: "habits.add",
    class: "habits",
    classLabel: "Habits",
    level: "propose",
    levelLabel: "Propose",
    outcome: "done",
    outcomeLabel: "Done",
    approver: "device",
    approverLabel: "You, on a paired device",
    approvedAt: AT - 30_000,
    what: "run habits.add: Morning digest",
    why: "You asked for a daily summary",
    basedOn: "Your message this morning",
    rule: "no-deletion",
    ruleTitle: "Never delete data without asking.",
  },
];

beforeEach(() => {
  localStorage.clear();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
  reads = [];
  handlers["mono.actionLog"] = (p: never) => {
    const params = p as { class?: string; outcome?: string };
    reads.push(p as Record<string, unknown>);
    const entries = ENTRIES.filter((e) => (!params.class || e.class === params.class) && (!params.outcome || e.outcome === params.outcome));
    return {
      entries,
      more: false,
      classes: [
        { id: "terminals", label: "Terminals" },
        { id: "habits", label: "Habits" },
      ],
      outcomes: [
        { id: "done", label: "Done" },
        { id: "refused", label: "Refused" },
      ],
    };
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

describe("Mono action log", () => {
  it("says who approved a row and when", () => {
    const line = metaLine(ENTRIES[1] as never);
    expect(line).toContain("Done");
    expect(line).toContain("Propose level");
    expect(line).toContain("approved by You, on a paired device at");
    expect(metaLine(ENTRIES[0] as never)).not.toContain("approved");
  });

  it("shows the level only on an old Observe or Propose row", () => {
    const act = { seq: 9, at: AT, action: "habits.add", class: "habits", classLabel: "Habits", level: "act", levelLabel: "Act", outcome: "done", outcomeLabel: "Done", what: "add a habit" };
    expect(metaLine(act as never)).not.toContain("level");
    expect(metaLine(act as never)).toContain("Habits");
    expect(metaLine(ENTRIES[0] as never)).toContain("Observe level");
  });

  it("lists what the Mono changed, why, and on what it based it", async () => {
    mount(`/monos/${MONO}/profile/log`);
    const row = await screen.findByTestId("mono-action-2");
    expect(within(row).getByText("run habits.add: Morning digest")).toBeInTheDocument();
    expect(within(row).getByText("Why: You asked for a daily summary")).toBeInTheDocument();
    expect(within(row).getByText("Based on: Your message this morning")).toBeInTheDocument();
    expect(within(row).getByText("Hard rule: Never delete data without asking.")).toBeInTheDocument();
    expect(screen.getByTestId("mono-action-3")).toBeInTheDocument();
    // Nothing on the page can change a row.
    expect(screen.queryByRole("button", { name: /delete|edit|remove/i })).toBeNull();
  });

  it("filters by class and outcome through the desktop", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile/log`);
    await screen.findByTestId("mono-action-2");
    await user.selectOptions(screen.getByLabelText("Filter by outcome"), "refused");
    await waitFor(() => expect(screen.queryByTestId("mono-action-2")).toBeNull());
    expect(screen.getByTestId("mono-action-3")).toBeInTheDocument();
    expect(reads.at(-1)).toMatchObject({ monoId: MONO, outcome: "refused" });
    await user.selectOptions(screen.getByLabelText("Filter by kind of action"), "habits");
    expect(await screen.findByText("Nothing matches these filters.")).toBeInTheDocument();
    expect(reads.at(-1)).toMatchObject({ class: "habits", outcome: "refused" });
  });

  it("pages older rows by the last row it has, past 200", async () => {
    const user = userEvent.setup();
    const row = (seq: number) => ({ seq, at: AT - seq, action: "habits.add", class: "habits", classLabel: "Habits", level: "act", levelLabel: "Act", outcome: "done", outcomeLabel: "Done", what: `change ${seq}` });
    const all = Array.from({ length: 260 }, (_, i) => row(260 - i));
    handlers["mono.actionLog"] = (p: never) => {
      const params = p as { before?: number; limit?: number };
      reads.push(p as Record<string, unknown>);
      const rest = all.filter((e) => params.before === undefined || e.seq < params.before);
      const entries = rest.slice(0, params.limit ?? 50);
      return { entries, more: rest.length > entries.length, classes: [], outcomes: [] };
    };
    mount(`/monos/${MONO}/profile/log`);
    await screen.findByTestId("mono-action-260");
    expect(screen.queryByTestId("mono-action-210")).toBeNull();
    for (const oldest of [211, 161, 111, 61]) {
      await user.click(await screen.findByRole("button", { name: "Show older" }));
      await screen.findByTestId(`mono-action-${oldest - 50}`);
    }
    // 250 rows loaded: past the old 200-row cap, and each page asked for rows before the last one shown.
    expect(screen.getByTestId("mono-action-11")).toBeInTheDocument();
    expect(reads.map((r) => r.before)).toEqual([undefined, 211, 161, 111, 61]);
    await user.click(await screen.findByRole("button", { name: "Show older" }));
    expect(await screen.findByTestId("mono-action-1")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Show older" })).toBeNull();
  });

  it("is linked from the profile", async () => {
    mount(`/monos/${MONO}/profile`);
    const link = await screen.findByTestId("mono-action-log-link");
    expect(link).toHaveAttribute("href", `/d/${DESKTOP_ID}/monos/${MONO}/profile/log`);
  });
});
