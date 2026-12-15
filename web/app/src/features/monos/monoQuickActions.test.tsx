// A Mono's actions in its profile (`quickActions` of `mono.profile`, `mono.runAction`) against the real link wired to
// the mock desktop: a control device runs one, a read-only device only sees them, and one whose category is gone
// cannot run.
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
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

beforeAll(() => {
  window.matchMedia = ((query: string) => ({ matches: false, media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never;
  Element.prototype.scrollIntoView ??= () => {};
});

const original = { ...FIXTURE_HANDLERS };
const handlers = FIXTURE_HANDLERS as unknown as Record<string, (p: never, c: never) => unknown>;
let previous: PersistAdapter;
const MONO = "mono-example";
let runs: unknown[];

beforeEach(() => {
  localStorage.clear();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
  runs = [];
  const profile = original["mono.profile"] as unknown as (p: never, c: never) => Record<string, unknown>;
  handlers["mono.profile"] = (p: never, c: never) => ({
    ...profile(p, c),
    quickActions: [
      { id: "qa000000000001", name: "Review open PRs", prompt: "Review the open PRs", category: "Review fixes", level: "act", levelLabel: "Act", unavailable: null },
      { id: "qa000000000002", name: "Upgrade the VPS", prompt: "Upgrade it", category: "Gone", level: null, levelLabel: null, unavailable: "The task category \"Gone\" was removed." },
    ],
  });
  handlers["mono.runAction"] = (p: never) => {
    runs.push(p);
    return { queued: true, messageId: "message-example-0001" };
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

describe("Mono actions", () => {
  it("runs one from the profile and says it went to the chat", async () => {
    mount(`/monos/${MONO}/profile`);
    const list = await screen.findByTestId("mono-quick-actions");
    expect(list).toHaveTextContent("Review open PRs");
    expect(list).toHaveTextContent("Review fixes · Act");
    fireEvent.click(screen.getByRole("button", { name: "Run Review open PRs" }));
    await waitFor(() => expect(runs).toEqual([{ monoId: MONO, actionId: "qa000000000001" }]));
    expect(await screen.findByRole("status")).toHaveTextContent('Sent "Review open PRs" to the chat.');
  });

  it("cannot run one whose task category was removed", async () => {
    mount(`/monos/${MONO}/profile`);
    expect(await screen.findByText('The task category "Gone" was removed.')).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Run Upgrade the VPS" })).toBeDisabled();
  });

  it("is shown without Run buttons on a read-only device", async () => {
    mount(`/monos/${MONO}/profile`, { permission: "read" });
    expect(await screen.findByTestId("mono-quick-actions")).toHaveTextContent("Review open PRs");
    expect(screen.queryByRole("button", { name: /^Run / })).toBeNull();
    expect(runs).toEqual([]);
  });
});
