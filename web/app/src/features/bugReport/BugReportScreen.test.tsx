// The bug-report screen over the mock desktop: the report is redacted before it is shown, GitHub gets a prefilled
// public issue only when asked, and a Mono gets the report in its message box, never sent for the person.
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { FIXTURE_HANDLERS, FixtureError } from "@monoptah/mock-desktop";
import { MemoryPersistAdapter, registerPersistAdapter, type PersistAdapter } from "@/data";
import { resetSessionActivity } from "@/features/sessions/activityStore";
import { DESKTOP_ID, connectMockDesktop, seedWorkspace, type MockLinkOptions } from "@/features/sessions/dev/mockLink";
import { stubTranscriptLayout } from "@/features/transcript/layoutStub";
import { resetLinkConnections } from "@/link";
import { clearLinkStores } from "@/link/store.ts";
import { createQueryClient } from "@/lib/queryClient";
import { createAppRouter } from "@/router";
import { clearHooks } from "@/ui/hooks";
import { clearSlots } from "@/ui/slots";
import { readChatDraft, resetChatDrafts } from "@/features/composer/chatDraft";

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
});

const original = { ...FIXTURE_HANDLERS };
let previous: PersistAdapter;

beforeEach(() => {
  localStorage.clear();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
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
  resetChatDrafts();
  vi.restoreAllMocks();
});

function mount(path = "report-bug", options: MockLinkOptions = {}) {
  connectMockDesktop({
    ...options,
    seed: (desktop) => {
      seedWorkspace(desktop);
      options.seed?.(desktop);
    },
  });
  const queryClient = createQueryClient();
  const router = createAppRouter({ history: createMemoryHistory({ initialEntries: [`/d/${DESKTOP_ID}/${path}`] }), queryClient });
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
}


const TOKEN = ["ghp_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8"].join("");

describe("report a bug", () => {
  it("shows the redacted report and warns that GitHub is public", async () => {
    mount();
    const box = await screen.findByLabelText("What went wrong");
    await userEvent.type(box, `Sidebar is empty, token ${TOKEN}`);
    const preview = screen.getByTestId("bug-report-preview");
    expect(preview).toHaveTextContent("Sidebar is empty");
    expect(preview.textContent).not.toContain("a1B2c3D4");
    expect(screen.getByText(/GitHub issues on hhoangg\/zptah are public/)).toBeInTheDocument();
  });

  it("opens a prefilled GitHub issue without the token", async () => {
    const open = vi.spyOn(window, "open").mockImplementation(() => null);
    mount();
    await userEvent.type(await screen.findByLabelText("What went wrong"), `broken ${TOKEN}`);
    await userEvent.click(screen.getByRole("button", { name: "Open GitHub issue" }));
    expect(open).toHaveBeenCalledTimes(1);
    const url = String(open.mock.calls[0]?.[0]);
    expect(url).toContain("https://github.com/hhoangg/zptah/issues/new?template=bug_report.yml");
    expect(url).not.toContain("a1B2c3D4");
  });

  it("puts the report in the chosen Mono's message box and does not send it", async () => {
    mount();
    await userEvent.type(await screen.findByLabelText("What went wrong"), `broken ${TOKEN}`);
    await userEvent.click(await screen.findByRole("button", { name: "Send to Mono" }));
    await waitFor(() => expect(readChatDraft(DESKTOP_ID, "mono:mono-example")).toContain("broken"));
    expect(readChatDraft(DESKTOP_ID, "mono:mono-example")).not.toContain("a1B2c3D4");
  });
});
