// The playbook in the Mono profile (`mono.file` with `playbook`, `nightlyCheck` of `mono.profile`) against the real
// link wired to the mock desktop. The PWA reads the playbook; only the desktop writes it and turns the check on.
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { render, screen } from "@testing-library/react";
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
let files: string[];

beforeEach(() => {
  localStorage.clear();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
  files = [];
  const profile = original["mono.profile"] as unknown as (p: never, c: never) => Record<string, unknown>;
  handlers["mono.profile"] = (p: never, c: never) => ({ ...profile(p, c), nightlyCheck: true });
  handlers["mono.file"] = (p: never) => {
    const file = (p as { file: string }).file;
    files.push(file);
    return { text: file === "playbook" ? "# Steps\n\n1. Watch zptah PRs" : "Other", hash: "example-hash-0003" };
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

describe("Mono playbook", () => {
  it("is linked from the profile with the nightly check state", async () => {
    mount(`/monos/${MONO}/profile`);
    const link = await screen.findByTestId("mono-mind-playbook");
    expect(link).toHaveAttribute("href", `/d/${DESKTOP_ID}/monos/${MONO}/profile/file/playbook?mind=playbook`);
    expect(await screen.findByTestId("mono-nightly-check")).toHaveTextContent("Nightly check on");
  });

  it("is shown read only", async () => {
    mount(`/monos/${MONO}/profile/file/playbook?mind=playbook`);
    expect(await screen.findByRole("heading", { level: 1, name: "Playbook" })).toBeInTheDocument();
    const text = await screen.findByRole("textbox", { name: "Playbook" });
    expect(text).toHaveAttribute("readonly");
    expect(text).toHaveValue("# Steps\n\n1. Watch zptah PRs");
    expect(files).toContain("playbook");
    expect(screen.queryByRole("button", { name: /save/i })).toBeNull();
    expect(screen.getByText("Viewing only. Edit the playbook on your desktop.")).toBeInTheDocument();
  });
});
