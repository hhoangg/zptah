// U-09 (P2): profile, documents, habit, document and Soul/Memory viewer, edit and create, against the real link
// wired to the mock desktop. `mono.*` handlers are replaced by fixtures that record every call.
import { QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { FIXTURE_HANDLERS, FixtureError } from "@monoptah/mock-desktop";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { MemoryPersistAdapter, registerPersistAdapter, type PersistAdapter } from "@/data";
import { resetLinkConnections } from "@/link";
import { clearLinkStores } from "@/link/store.ts";
import { resetSessionActivity } from "@/features/sessions/activityStore";
import { KNOWN_CAPABILITIES } from "@monoptah/protocol";
import { DESKTOP_ID, connectMockDesktop, seedWorkspace, type MockLinkOptions } from "@/features/sessions/dev/mockLink";
import { resetMonoSeen } from "@/features/sessions/monoSeen";
import { stubTranscriptLayout } from "@/features/transcript/layoutStub";
import { createQueryClient } from "@/lib/queryClient";
import { createAppRouter } from "@/router";
import { clearHooks } from "@/ui/hooks";
import { clearSlots } from "@/ui/slots";
import { MONO_ACCENTS_KEY, reloadMonoAccents } from "./monoAccent";
import { MONO_MASCOT_NAMES } from "./monoLook";
import { reloadMonoPrefs } from "./monoPrefs";
import { NAME_AUTOSAVE_MS } from "./MonoEditScreen";

beforeAll(() => {
  window.matchMedia = ((query: string) => ({ matches: false, media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never;
  stubTranscriptLayout();
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => {};
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
});

const original = { ...FIXTURE_HANDLERS };
const handlers = FIXTURE_HANDLERS as unknown as Record<string, (p: never, c: never) => unknown>;
let calls: Array<{ method: string; params: Record<string, unknown> }>;
let previous: PersistAdapter;

const NOW = Date.now();
const PROFILE = {
  status: "Idle · last active 2h ago",
  state: "idle",
  contributions: { total: 1234, streak: 5, levels: Array.from({ length: 26 * 7 }, (_, i) => i % 5) },
  today: { merged: 3, additions: 1200, deletions: 80, sessions: 4, habitsRan: 1, habitsTotal: 2 },
  upNext: [{ id: "h1", name: "Morning digest", schedule: "Every day 8:00", when: "in 3h", running: false }],
  habits: [
    {
      id: "h1",
      name: "Morning digest",
      instructions: "Write a **digest** of yesterday.",
      schedule: "Every day 8:00",
      enabled: true,
      when: "in 3h",
      running: false,
      lastOutcome: "ok",
      lastError: null,
      runs: [{ at: NOW - 3_600_000, durationMs: 75_000, outcome: "ok", report: "Sent 3 notes", error: null }],
    },
  ],
  documents: Array.from({ length: 6 }, (_, i) => ({ id: `doc-${i}`, title: `Doc ${i}`, kind: i === 1 ? "visual" : "note", summary: "", updatedAt: NOW - i * 3_600_000 })),
};

beforeEach(() => {
  localStorage.clear();
  reloadMonoPrefs();
  reloadMonoAccents();
  resetMonoSeen();
  previous = registerPersistAdapter(new MemoryPersistAdapter());
  calls = [];
  const record = (method: string) => (p: never, c: never) => {
    calls.push({ method, params: p as Record<string, unknown> });
    return (original as unknown as Record<string, (p: never, c: never) => unknown>)[method]!(p, c);
  };
  for (const method of ["mono.update", "mono.create", "mono.saveFile", "mono.reset", "mono.delete"]) handlers[method] = record(method);
  handlers["mono.profile"] = (p: never) => {
    calls.push({ method: "mono.profile", params: p as Record<string, unknown> });
    return PROFILE;
  };
  handlers["mono.file"] = (p: never) => ({ text: `Text of ${(p as { file: string }).file}`, hash: "h" });
  handlers["mono.document"] = (p: never) => {
    const id = (p as { documentId: string }).documentId;
    if (id === "doc-1") {
      return { title: "Visual one", kind: "visual", body: "", tree: { kind: "gauge", label: "CPU", value: 40, min: 0, max: 100, color: "accent" } };
    }
    return { title: "Notes", kind: "note", body: "# Heading\n\nSome **bold** text <img src=x onerror=alert(1)>" };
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
  return { router };
}

const MONO = "mono-example";
const called = (method: string) => calls.filter((call) => call.method === method);

describe("profile (F-76)", () => {
  it("renders identity, today tiles, contributions, up next, habits, documents and projects from the fixture", async () => {
    mount(`/monos/${MONO}/profile`);
    expect(await screen.findByRole("heading", { level: 1, name: "Profile" })).toBeInTheDocument();
    expect(await screen.findByText("PRs merged")).toBeInTheDocument();
    expect(screen.getByText("+1,200")).toBeInTheDocument();
    expect(screen.getByText("1/2")).toBeInTheDocument();
    expect(screen.getByText("1,234")).toBeInTheDocument();
    expect(screen.getByText("5-day streak")).toBeInTheDocument();
    expect(screen.getByRole("img", { name: /Contributions/ })).toBeInTheDocument();
    const upNext = screen.getByRole("heading", { name: "Up next" }).closest("section")!;
    expect(within(upNext).getByRole("link", { name: /Morning digest/ })).toHaveAttribute("href", `/d/${DESKTOP_ID}/monos/${MONO}/profile/habit/h1`);
    // Five newest documents and a "See all" row for the sixth.
    expect(screen.getByRole("link", { name: "Open Doc 0" })).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Open Doc 5" })).toBeNull();
    expect(screen.getByRole("link", { name: "See all 6 documents" })).toHaveAttribute("href", `/d/${DESKTOP_ID}/monos/${MONO}/profile/documents`);
    const projects = screen.getByRole("heading", { name: "Projects" }).closest("section")!;
    expect(within(projects).getAllByRole("listitem").length).toBeGreaterThan(0);
    expect(screen.getByRole("link", { name: "Edit" })).toBeInTheDocument();
  });

  it("is allowed for a read-only device, without Edit, and has a refresh button", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile`, { permission: "read" });
    expect(await screen.findByText("PRs merged")).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Edit" })).toBeNull();
    const before = called("mono.profile").length;
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => expect(called("mono.profile").length).toBeGreaterThan(before));
  });

  it("lists all documents on the documents page, newest first", async () => {
    mount(`/monos/${MONO}/profile/documents`);
    expect(await screen.findByRole("heading", { level: 1, name: "Documents" })).toBeInTheDocument();
    const links = await screen.findAllByRole("link", { name: /^Open Doc/ });
    expect(links.map((link) => link.getAttribute("aria-label"))).toEqual(["Open Doc 0", "Open Doc 1", "Open Doc 2", "Open Doc 3", "Open Doc 4", "Open Doc 5"]);
  });
});

describe("habit (F-77)", () => {
  it("shows schedule, instructions as Markdown and the recent runs", async () => {
    mount(`/monos/${MONO}/profile/habit/h1`);
    expect(await screen.findByRole("heading", { level: 1, name: "Morning digest" })).toBeInTheDocument();
    expect(screen.getByText("Every day 8:00", { selector: "dd" })).toBeInTheDocument();
    expect(screen.getByText("digest", { selector: "strong" })).toBeInTheDocument();
    expect(screen.getByText(/Sent 3 notes/)).toBeInTheDocument();
    expect(screen.getByText(/1m 15s/)).toBeInTheDocument();
  });

  it("says when the habit is gone", async () => {
    mount(`/monos/${MONO}/profile/habit/nope`);
    expect(await screen.findByText("This habit is no longer there.")).toBeInTheDocument();
  });
});

describe("document page (F-76) and Soul and Memory viewer (F-79)", () => {
  it("renders a Markdown document through the safe renderer", async () => {
    mount(`/monos/${MONO}/profile/file/doc-0`);
    expect(await screen.findByRole("heading", { level: 1, name: "Notes" })).toBeInTheDocument();
    expect(await screen.findByText("Heading")).toBeInTheDocument();
    expect(document.querySelector("img")).toBeNull();
  });

  it("draws a visual document through the SVG renderer", async () => {
    mount(`/monos/${MONO}/profile/file/doc-1`);
    expect(await screen.findByTestId("visual-tree")).toBeInTheDocument();
    expect(screen.getByRole("img", { name: /CPU/ })).toBeInTheDocument();
  });

  it("shows Soul as read-only text with no Save and never calls mono.saveFile", async () => {
    mount(`/monos/${MONO}/profile/file/soul?mind=soul`);
    const field = await screen.findByRole("textbox", { name: "Soul" });
    expect(field).toHaveValue("Text of soul");
    expect(field).toHaveAttribute("readonly");
    expect(screen.queryByRole("button", { name: /save/i })).toBeNull();
    expect(called("mono.saveFile")).toHaveLength(0);
  });

  it.each(["soul", "memory", "Memory.md"])("treats a document called %s as a document, not the Mind viewer", async (name) => {
    mount(`/monos/${MONO}/profile/file/${name}`);
    expect(await screen.findByRole("heading", { level: 1, name: "Notes" })).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: /Soul|Memory/ })).toBeNull();
  });

  it("opens the Mind viewer from the profile's Soul and Memory links", async () => {
    mount(`/monos/${MONO}/profile`);
    const soul = await screen.findByRole("link", { name: /Soul/ });
    expect(soul).toHaveAttribute("href", `/d/${DESKTOP_ID}/monos/${MONO}/profile/file/soul?mind=soul`);
  });

  it("shows Memory the same way, also for a read-only device", async () => {
    mount(`/monos/${MONO}/profile/file/memory?mind=memory`, { permission: "read" });
    expect(await screen.findByRole("textbox", { name: "Memory" })).toHaveValue("Text of memory");
    expect(screen.queryByRole("button", { name: /save/i })).toBeNull();
  });
});

describe("edit (F-78)", () => {
  it("autosaves the name 600 ms after typing stops with mono.update", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
      mount(`/monos/${MONO}/profile/edit`);
      const field = await screen.findByRole("textbox", { name: "Name" });
      await user.clear(field);
      await user.type(field, "Renamed");
      expect(NAME_AUTOSAVE_MS).toBe(600);
      // Not yet: 300 ms is shorter than the debounce.
      await act(async () => {
        vi.advanceTimersByTime(300);
      });
      expect(called("mono.update")).toHaveLength(0);
      await act(async () => {
        vi.advanceTimersByTime(NAME_AUTOSAVE_MS);
      });
      await waitFor(() => expect(called("mono.update")).toHaveLength(1));
      expect(called("mono.update")[0]?.params).toEqual({ monoId: MONO, name: "Renamed" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("tries a name again after a failed save instead of treating it as saved", async () => {
    const user = userEvent.setup();
    let first = true;
    handlers["mono.update"] = (p: never, c: never) => {
      calls.push({ method: "mono.update", params: p as Record<string, unknown> });
      if (first) {
        first = false;
        throw new FixtureError("Could not reach the desktop");
      }
      return (original as unknown as Record<string, (p: never, c: never) => unknown>)["mono.update"]!(p, c);
    };
    mount(`/monos/${MONO}/profile/edit`);
    const field = await screen.findByRole("textbox", { name: "Name" });
    await user.clear(field);
    await user.type(field, "Renamed");
    await waitFor(() => expect(called("mono.update")).toHaveLength(1), { timeout: 3000 });
    expect(await screen.findByText(/Could not reach the desktop|Could not save/)).toBeInTheDocument();
    // The same name typed again is saved: the failed one was never counted as saved.
    await user.clear(field);
    await user.type(field, "Renamed");
    await waitFor(() => expect(called("mono.update")).toHaveLength(2), { timeout: 3000 });
    expect(called("mono.update")[1]?.params).toEqual({ monoId: MONO, name: "Renamed" });
  });

  it("undoes only the project whose save failed when two toggles overlap", async () => {
    const user = userEvent.setup();
    handlers["mono.update"] = (p: never, c: never) => {
      calls.push({ method: "mono.update", params: p as Record<string, unknown> });
      if ((p as { addProject?: string }).addProject === "proj-gamma") throw new FixtureError("nope");
      return (original as unknown as Record<string, (p: never, c: never) => unknown>)["mono.update"]!(p, c);
    };
    mount(`/monos/${MONO}/profile/edit`);
    const gamma = await screen.findByRole("checkbox", { name: "Gamma Service" });
    const beta = screen.getByRole("checkbox", { name: "Example Beta" });
    await user.click(gamma);
    await user.click(beta);
    await waitFor(() => expect(called("mono.update")).toHaveLength(2));
    await waitFor(() => expect(gamma).not.toBeChecked());
    expect(beta).toBeChecked();
  });

  it("moves between the mascots with the arrow keys", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile/edit`);
    const group = await screen.findByRole("radiogroup", { name: "Mascot" });
    const radios = within(group).getAllByRole("radio");
    const selected = radios.findIndex((radio) => radio.getAttribute("aria-checked") === "true");
    expect(selected).toBeGreaterThanOrEqual(0);
    // One tab stop: the selected radio.
    expect(radios.filter((radio) => radio.tabIndex === 0)).toEqual([radios[selected]]);
    radios[selected]!.focus();
    await user.keyboard("{ArrowRight}");
    const expected = MONO_MASCOT_NAMES[(selected + 1) % MONO_MASCOT_NAMES.length]!;
    await waitFor(() => expect(called("mono.update").map((call) => call.params)).toEqual([{ monoId: MONO, mascot: expected }]));
    expect(within(group).getByRole("radio", { name: expected })).toHaveFocus();
  });

  it("names the colours and moves between them with the arrow keys", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile/edit`);
    const group = await screen.findByRole("radiogroup", { name: "Color" });
    const radios = within(group).getAllByRole("radio");
    expect(radios.map((radio) => radio.getAttribute("aria-label"))).toEqual(["Blue", "Red", "Yellow", "Green", "Pink", "Purple", "Teal", "Orange", "Violet"]);
    // The desktop's own colour is not one of the swatches: the first radio is then the one tab stop.
    expect(radios.filter((radio) => radio.tabIndex === 0)).toEqual([radios[0]]);
    radios[0]!.focus();
    await user.keyboard("{End}");
    await waitFor(() => expect(radios[radios.length - 1]).toHaveAttribute("aria-checked", "true"));
  });

  it("offers Same as the Mono for the sessions it starts, saved as null", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile/edit`, {
      seed: (desktop) => void ((desktop.world.monos() as unknown as Array<Record<string, unknown>>)[0]!.subsessions = { harness: "codex", model: "example-model-2" }),
    });
    const same = await screen.findByRole("button", { name: "Same as Example Mono" });
    expect(same).toHaveAttribute("aria-pressed", "false");
    expect(await screen.findByRole("button", { name: /Sessions it starts: Example Model Two/ })).toBeInTheDocument();
    await user.click(same);
    await waitFor(() => expect(called("mono.update").map((call) => call.params)).toEqual([{ monoId: MONO, subsessions: null }]));
  });

  it("shows Same as the Mono as the choice while no model is set, not the app's current model", async () => {
    mount(`/monos/${MONO}/profile/edit`);
    expect(await screen.findByRole("button", { name: "Same as Example Mono" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "Choose a model for sessions it starts" })).toBeInTheDocument();
  });

  it("saves the mascot, the colour and an assigned project one change at a time", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile/edit`);
    await user.click(await screen.findByRole("radio", { name: "robot" }));
    await user.click(within(screen.getByRole("radiogroup", { name: "Color" })).getByRole("radio", { name: "Red" }));
    await user.click(screen.getByRole("checkbox", { name: "Gamma Service" }));
    await waitFor(() => expect(called("mono.update")).toHaveLength(3));
    expect(called("mono.update").map((call) => call.params)).toEqual([
      { monoId: MONO, mascot: "robot" },
      { monoId: MONO, color: "#ea603e" },
      { monoId: MONO, addProject: "proj-gamma" },
    ]);
    expect(screen.getByRole("radio", { name: "robot" })).toHaveAttribute("aria-checked", "true");
  });

  it("saves a name typed just before Back, and the reopened screen shows it", async () => {
    const user = userEvent.setup();
    // A desktop that keeps the name it was given.
    let name: string | undefined;
    const list = handlers["workspace.list"]!;
    handlers["workspace.list"] = (p: never, c: never) => {
      const result = list(p, c) as { monos: Array<{ id: string; name: string }> };
      return name ? { ...result, monos: result.monos.map((mono) => (mono.id === MONO ? { ...mono, name } : mono)) } : result;
    };
    const update = handlers["mono.update"]!;
    handlers["mono.update"] = (p: never, c: never) => {
      name = (p as { name?: string }).name ?? name;
      return update(p, c);
    };
    const { router } = mount(`/monos/${MONO}/profile/edit`);
    const field = await screen.findByRole("textbox", { name: "Name" });
    await user.clear(field);
    await user.type(field, "Renamed");
    await user.click(await screen.findByRole("link", { name: "Back" }));
    await screen.findByRole("heading", { level: 1, name: "Profile" });
    await waitFor(() => expect(called("mono.update")).toHaveLength(1));
    await act(async () => {
      await router.navigate({ to: "/d/$desktopId/monos/$monoId/profile/edit", params: { desktopId: DESKTOP_ID, monoId: MONO } });
    });
    expect(await screen.findByRole("textbox", { name: "Name" })).toHaveValue("Renamed");
  });

  describe("the Mono's model", () => {
    // A desktop that remembers what `session.configure` set, as the real one does, so reopening can be checked.
    const catalogOf = (model: string, effort: string) => ({
      harnesses: [
        { id: "claude", label: "Claude" },
        { id: "codex", label: "Codex" },
      ],
      models: [
        { id: "example-model-1", harness: "claude", name: "Example Model One", provider: "example", settings: [] },
        {
          id: "example-model-2",
          harness: "codex",
          name: "Example Model Two",
          provider: "example",
          settings: [{ id: "effort", label: "Effort", kind: "select", value: "medium", options: [{ value: "low", label: "Low" }, { value: "medium", label: "Medium" }, { value: "high", label: "High" }] }],
        },
      ],
      runtimeModes: [
        { id: "supervised", label: "Supervised", hint: "Ask" },
        { id: "auto", label: "Auto", hint: "Run" },
      ],
      accounts: [{ id: "example-account", provider: "claude", label: "Example account", isDefault: true }],
      current: { harness: model === "example-model-1" ? "claude" : "codex", model, modelSettings: model === "example-model-2" ? { effort } : {}, runtimeMode: "supervised" },
    });
    let saved: { model: string; effort: string };
    let narrow: typeof window.matchMedia;
    beforeEach(() => {
      narrow = window.matchMedia;
      // A centered dialog (640px and wider): the bottom sheet of a phone animates with timers jsdom never ends.
      window.matchMedia = ((query: string) => ({ matches: query.includes("min-width"), media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as never;
      saved = { model: "example-model-1", effort: "medium" };
      handlers["models.list"] = () => catalogOf(saved.model, saved.effort);
      handlers["session.configure"] = (p: never) => {
        const params = p as { conversationId: string; model?: string; modelSettings?: { effort?: string } };
        calls.push({ method: "session.configure", params: params as unknown as Record<string, unknown> });
        if (params.model) saved = { model: params.model, effort: params.modelSettings?.effort ?? saved.effort };
        return { conversationId: params.conversationId, accepted: true };
      };
    });

    afterEach(() => {
      window.matchMedia = narrow;
    });

    const pickSecondModel = async (user: ReturnType<typeof userEvent.setup>) => {
      await user.click(await screen.findByRole("button", { name: "Model: Example Model One" }));
      await user.click(await screen.findByRole("button", { name: /^Codex/ }));
      await user.click(await screen.findByRole("button", { name: /Example Model Two/ }));
      await user.keyboard("{Escape}");
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    };

    it("sends a model pick made just before Back, and the reopened screen shows it", async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true });
      try {
        const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
        const { router } = mount(`/monos/${MONO}/profile/edit`);
        await pickSecondModel(user);
        // Back at once: nowhere near the debounce.
        expect(called("session.configure")).toHaveLength(0);
        await user.click(await screen.findByRole("link", { name: "Back" }));
        await screen.findByRole("heading", { level: 1, name: "Profile" });
        await waitFor(() => expect(called("session.configure")).toHaveLength(1));
        expect(called("session.configure")[0]?.params).toMatchObject({ conversationId: `mono:${MONO}`, harness: "codex", model: "example-model-2" });
        await act(async () => {
          await router.navigate({ to: "/d/$desktopId/monos/$monoId/profile/edit", params: { desktopId: DESKTOP_ID, monoId: MONO } });
        });
        expect(await screen.findByRole("button", { name: /^Model: Example Model Two/ })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Model: Example Model One" })).toBeNull();
      } finally {
        vi.useRealTimers();
      }
    });

    it("shows the picked model at once on reopening, before the desktop has answered", async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true });
      try {
        const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
        let answer: () => void = () => {};
        const gate = new Promise<void>((resolve) => (answer = resolve));
        const configure = handlers["session.configure"]!;
        handlers["session.configure"] = async (p: never, c: never) => {
          await gate;
          return configure(p, c);
        };
        const { router } = mount(`/monos/${MONO}/profile/edit`);
        await pickSecondModel(user);
        await user.click(await screen.findByRole("link", { name: "Back" }));
        await screen.findByRole("heading", { level: 1, name: "Profile" });
        await act(async () => {
          await router.navigate({ to: "/d/$desktopId/monos/$monoId/profile/edit", params: { desktopId: DESKTOP_ID, monoId: MONO } });
        });
        expect(await screen.findByRole("button", { name: /^Model: Example Model Two/ })).toBeInTheDocument();
        await act(async () => answer());
      } finally {
        vi.useRealTimers();
      }
    });

    it("says Saving and then Saved while a model pick goes to the desktop", async () => {
      const user = userEvent.setup();
      mount(`/monos/${MONO}/profile/edit`);
      await pickSecondModel(user);
      expect(await screen.findByText("Saving…")).toBeInTheDocument();
      expect(await screen.findByText("Saved")).toBeInTheDocument();
      expect(called("session.configure")).toHaveLength(1);
    });

    it("offers no Full access on a desktop without monoFullAccess, and says it is set on the computer", async () => {
      const user = userEvent.setup();
      mount(`/monos/${MONO}/profile/edit`, { capabilities: KNOWN_CAPABILITIES.filter((name) => name !== "monoFullAccess") });
      await user.click(await screen.findByRole("button", { name: "Access: Supervised" }));
      const menu = await screen.findByRole("menu");
      expect(within(menu).getAllByRole("menuitemradio")).toHaveLength(3);
      expect(within(menu).queryByRole("menuitemradio", { name: /Full access/ })).toBeNull();
      expect(within(menu).getByText("Full access can be set on the computer.")).toBeInTheDocument();
    });
  });

  it("keeps the chat colour on this device only", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile/edit`);
    await user.click(within(await screen.findByRole("radiogroup", { name: "Chat color" })).getByRole("radio", { name: "Violet" }));
    expect(JSON.parse(localStorage.getItem(MONO_ACCENTS_KEY) ?? "{}")).toEqual({ [`${DESKTOP_ID}:${MONO}`]: "violet" });
    expect(called("mono.update")).toHaveLength(0);
  });

  it("is control only: a read-only device sees why and no controls", async () => {
    mount(`/monos/${MONO}/profile/edit`, { permission: "read" });
    expect(await screen.findByText(/Read only: this device can look at/)).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Name" })).toBeNull();
    expect(screen.queryByRole("radio")).toBeNull();
    expect(called("mono.update")).toHaveLength(0);
  });
});

describe("edit: heartbeat, messages from other Monos, browser and account", () => {
  const NO_BROWSER_SETUP = { capabilities: KNOWN_CAPABILITIES.filter((name) => name !== "monoBrowser" && name !== "monoBrowserSetup") };
  const BROWSER = {
    enabled: true,
    profile: "Work",
    trust: "full-auto",
    trustLabel: "Full auto",
    blockedOrigins: ["https://bank.example"],
    allowedOrigins: ["https://a.example", "https://b.example"],
    blockedCount: 1,
    allowedCount: 2,
    activity: [{ at: NOW - 60_000, tool: "browser_click", summary: "click Buy", site: "https://a.example" }],
  };
  // A desktop that keeps what `mono.update` set, as the real one does, so the read-back can be checked.
  function withSettings(initial: Record<string, unknown> = {}) {
    const state: Record<string, unknown> = { heartbeatMinutes: 30, heartbeatIntervals: [15, 30, 60, 120], acceptPeerMessages: true, browser: BROWSER, ...initial };
    handlers["mono.profile"] = (p: never) => {
      calls.push({ method: "mono.profile", params: p as Record<string, unknown> });
      return { ...PROFILE, ...state };
    };
    handlers["mono.update"] = (p: never, c: never) => {
      calls.push({ method: "mono.update", params: p as Record<string, unknown> });
      const change = p as { heartbeatMinutes?: number; acceptPeerMessages?: boolean };
      if (change.heartbeatMinutes !== undefined) state.heartbeatMinutes = change.heartbeatMinutes;
      if (change.acceptPeerMessages !== undefined) state.acceptPeerMessages = change.acceptPeerMessages;
      return (original as unknown as Record<string, (p: never, c: never) => unknown>)["mono.update"]!(p, c);
    };
    return state;
  }

  it("shows the current heartbeat and saves another interval or off", async () => {
    const user = userEvent.setup();
    withSettings({ heartbeatMinutes: 60 });
    mount(`/monos/${MONO}/profile/edit`);
    const group = await screen.findByRole("radiogroup", { name: "Heartbeat" });
    const radios = within(group).getAllByRole("radio");
    expect(radios.map((radio) => radio.textContent)).toEqual(["Off", "15m", "30m", "1h", "2h"]);
    expect(within(group).getByRole("radio", { name: "Heartbeat after 1h quiet" })).toHaveAttribute("aria-checked", "true");
    await user.click(within(group).getByRole("radio", { name: "Heartbeat after 15m quiet" }));
    await waitFor(() => expect(called("mono.update").map((call) => call.params)).toEqual([{ monoId: MONO, heartbeatMinutes: 15 }]));
    await waitFor(() => expect(within(group).getByRole("radio", { name: "Heartbeat after 15m quiet" })).toHaveAttribute("aria-checked", "true"));
    await user.click(within(group).getByRole("radio", { name: "Heartbeat off" }));
    await waitFor(() => expect(called("mono.update").at(-1)?.params).toEqual({ monoId: MONO, heartbeatMinutes: 0 }));
    await waitFor(() => expect(within(group).getByRole("radio", { name: "Heartbeat off" })).toHaveAttribute("aria-checked", "true"));
  });

  it("offers only the intervals the protocol allows, whatever the desktop lists", async () => {
    withSettings({ heartbeatIntervals: [15, 45, 1000, 120] });
    mount(`/monos/${MONO}/profile/edit`);
    const group = await screen.findByRole("radiogroup", { name: "Heartbeat" });
    expect(within(group).getAllByRole("radio").map((radio) => radio.textContent)).toEqual(["Off", "15m", "2h"]);
  });

  it("goes back to the saved heartbeat when the desktop refuses the change", async () => {
    const user = userEvent.setup();
    withSettings({ heartbeatMinutes: 30 });
    handlers["mono.update"] = (p: never) => {
      calls.push({ method: "mono.update", params: p as Record<string, unknown> });
      throw new FixtureError("Could not reach the desktop");
    };
    mount(`/monos/${MONO}/profile/edit`);
    const group = await screen.findByRole("radiogroup", { name: "Heartbeat" });
    await user.click(within(group).getByRole("radio", { name: "Heartbeat after 2h quiet" }));
    expect(await screen.findByText(/Could not reach the desktop|Could not save/)).toBeInTheDocument();
    expect(within(group).getByRole("radio", { name: "Heartbeat after 30m quiet" })).toHaveAttribute("aria-checked", "true");
  });

  it("toggles messages from other Monos with the desktop's explanation", async () => {
    const user = userEvent.setup();
    withSettings({ acceptPeerMessages: true });
    mount(`/monos/${MONO}/profile/edit`);
    const toggle = await screen.findByRole("switch", { name: "Messages from other Monos" });
    expect(toggle).toBeChecked();
    expect(screen.getByText(/Other Monos can hand it a task with monos\.send\. It works on them only in its own projects, ranks them below your instructions, and they show in its chat\./)).toBeInTheDocument();
    await user.click(toggle);
    await waitFor(() => expect(called("mono.update").map((call) => call.params)).toEqual([{ monoId: MONO, acceptPeerMessages: false }]));
    await waitFor(() => expect(toggle).not.toBeChecked());
  });

  it("puts the peer switch back when the save fails", async () => {
    const user = userEvent.setup();
    withSettings({ acceptPeerMessages: true });
    handlers["mono.update"] = (p: never) => {
      calls.push({ method: "mono.update", params: p as Record<string, unknown> });
      throw new FixtureError("nope");
    };
    mount(`/monos/${MONO}/profile/edit`);
    const toggle = await screen.findByRole("switch", { name: "Messages from other Monos" });
    await user.click(toggle);
    await waitFor(() => expect(called("mono.update")).toHaveLength(1));
    await waitFor(() => expect(toggle).toBeChecked());
  });

  it("shows the browser read only, with its trust, sites and recent activity, and nothing to change", async () => {
    const user = userEvent.setup();
    withSettings();
    mount(`/monos/${MONO}/profile/edit`, NO_BROWSER_SETUP);
    const status = await screen.findByTestId("mono-browser-status");
    expect(within(status).getByText("Work")).toBeInTheDocument();
    expect(within(status).getByText("Full auto")).toBeInTheDocument();
    expect(within(status).getByText("https://bank.example")).toBeInTheDocument();
    expect(within(status).getByText("https://b.example")).toBeInTheDocument();
    const section = status.closest("section")!;
    expect(within(section).getByText(/browser_click\s+click Buy\s+https:\/\/a\.example/)).toBeInTheDocument();
    expect(screen.getByText("Change these on the computer.")).toBeInTheDocument();
    expect(screen.getAllByRole("heading", { name: "Browser" })).toHaveLength(1);
    expect(screen.queryByTestId("mono-browser-setup")).toBeNull();
    // No control inside the browser group, and clicking around it sends nothing.
    expect(within(section).queryAllByRole("button")).toEqual([]);
    expect(within(section).queryAllByRole("switch")).toEqual([]);
    expect(within(section).queryAllByRole("radio")).toEqual([]);
    expect(within(section).queryAllByRole("textbox")).toEqual([]);
    await user.click(status);
    expect(called("mono.update")).toEqual([]);
  });

  it("with browser setup offered, renders one Browser section: the controls plus the recent activity, no read-only status", async () => {
    withSettings();
    mount(`/monos/${MONO}/profile/edit`);
    const setup = await screen.findByTestId("mono-browser-setup");
    await within(setup).findByRole("switch", { name: "Use the browser" });
    expect(screen.getAllByRole("heading", { name: "Browser" })).toHaveLength(1);
    expect(screen.queryByTestId("mono-browser-status")).toBeNull();
    expect(screen.queryByText("Change these on the computer.")).toBeNull();
    expect(within(setup.closest("section")!).getByText(/browser_click\s+click Buy\s+https:\/\/a\.example/)).toBeInTheDocument();
  });

  it("says the browser is off, and lists no activity, when it is not set up", async () => {
    withSettings({ browser: { ...BROWSER, enabled: false, profile: null, activity: [] } });
    mount(`/monos/${MONO}/profile/edit`, NO_BROWSER_SETUP);
    const status = await screen.findByTestId("mono-browser-status");
    expect(within(status).getByText("Off")).toBeInTheDocument();
    expect(screen.queryByText("Recent activity")).toBeNull();
    expect(screen.getByText("Change these on the computer.")).toBeInTheDocument();
  });

  it("shows none of the three groups on a desktop that does not send them", async () => {
    handlers["mono.profile"] = (p: never) => {
      calls.push({ method: "mono.profile", params: p as Record<string, unknown> });
      return PROFILE;
    };
    mount(`/monos/${MONO}/profile/edit`);
    await screen.findByRole("textbox", { name: "Name" });
    await waitFor(() => expect(called("mono.profile").length).toBeGreaterThan(0));
    expect(screen.queryByRole("radiogroup", { name: "Heartbeat" })).toBeNull();
    expect(screen.queryByRole("switch", { name: "Messages from other Monos" })).toBeNull();
    expect(screen.queryByTestId("mono-browser-status")).toBeNull();
    expect(screen.queryByTestId("mono-hard-rules")).toBeNull();
  });

  it("lists the desktop's two hard rules read only, with how they are enforced", async () => {
    withSettings({
      browser: BROWSER,
      hardRules: [
        { id: "payments-ask", title: "Payments always ask.", enforced: "The browser asks before any payment." },
        { id: "no-credentials", title: "Never type passwords, one-time codes or recovery codes.", enforced: "The browser refuses typing into those fields." },
      ],
    });
    mount(`/monos/${MONO}/profile/edit`, NO_BROWSER_SETUP);
    const rules = await screen.findByTestId("mono-hard-rules");
    expect(within(rules).getByText("Payments always ask.")).toBeInTheDocument();
    expect(within(rules).getByText("The browser asks before any payment.")).toBeInTheDocument();
    expect(within(rules).getByText("Never type passwords, one-time codes or recovery codes.")).toBeInTheDocument();
    expect(within(rules).getByText("The browser refuses typing into those fields.")).toBeInTheDocument();
    expect(rules).toHaveAccessibleName("Hard rules");
    expect(within(rules).getAllByRole("listitem")).toHaveLength(2);
    expect(within(rules.closest("section")!).queryAllByRole("button")).toEqual([]);
    expect(screen.queryByRole("textbox", { name: /password/i })).toBeNull();
  });

  it("sets an account for the sessions it starts from the desktop's list, by id", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile/edit`);
    await user.click(await screen.findByRole("button", { name: "Choose a model for sessions it starts" }));
    await user.click(await screen.findByRole("button", { name: /^Account:/ }));
    await user.click(await screen.findByRole("radio", { name: "Example account" }));
    await waitFor(() => expect(called("mono.update")).toHaveLength(1));
    expect(called("mono.update")[0]?.params).toEqual({ monoId: MONO, subsessions: { harness: "claude", model: "example-model-1", account: "example-account" } });
    // An id and nothing else: no label, token or email travels with it.
    expect(JSON.stringify(called("mono.update")[0]?.params)).not.toMatch(/Example account|@|token/i);
  });

  it("keeps the account shown and drops it when another provider's model is picked", async () => {
    const user = userEvent.setup();
    mount(`/monos/${MONO}/profile/edit`, {
      seed: (desktop) => void ((desktop.world.monos() as unknown as Array<Record<string, unknown>>)[0]!.subsessions = { harness: "claude", model: "example-model-1", account: "example-account" }),
    });
    await user.click(await screen.findByRole("button", { name: /^Sessions it starts: Example Model One/ }));
    expect(await screen.findByRole("button", { name: "Account: Example account" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /Codex/ }));
    await user.click(await screen.findByRole("button", { name: /Example Model Two/ }));
    await waitFor(() => expect(called("mono.update")).toHaveLength(1));
    expect(called("mono.update")[0]?.params).toEqual({ monoId: MONO, subsessions: { harness: "codex", model: "example-model-2" } });
  });
});

describe("create Mono (F-75)", () => {
  it("creates with mono.create then mono.update and opens the chat", async () => {
    const user = userEvent.setup();
    const { router } = mount("/monos");
    await user.click(await screen.findByRole("button", { name: "New Mono" }));
    const dialog = await screen.findByTestId("create-mono");
    // Ten mascots and nine colours, the colours named and not labelled by their hex.
    expect(within(dialog).getAllByRole("radio").length).toBe(10 + 9);
    expect(within(dialog).getAllByRole("radio").every((radio) => !/^#/.test(radio.getAttribute("aria-label") ?? ""))).toBe(true);
    // A sheet below 640px (the test viewport matches no min-width query).
    expect(dialog.closest("[data-vaul-drawer]")).not.toBeNull();
    const create = within(dialog).getByRole("button", { name: "Create" });
    expect(create).toBeDisabled();
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "Scout");
    await user.click(within(dialog).getByRole("radio", { name: "ghost" }));
    await user.click(within(dialog).getByRole("radio", { name: "Green" }));
    await user.click(create);
    await waitFor(() => expect(router.state.location.pathname).toBe(`/d/${DESKTOP_ID}/monos/mono-created`));
    expect(called("mono.create")).toHaveLength(1);
    expect(called("mono.update")[0]?.params).toEqual({ monoId: "mono-created", name: "Scout", mascot: "ghost", color: "#39c363", addProject: "proj-alpha" });
  });

  it("is not offered to a read-only device", async () => {
    mount("/monos", { permission: "read" });
    await screen.findAllByTestId("mono-row");
    expect(screen.queryByRole("button", { name: "New Mono" })).toBeNull();
  });

  it("is not offered when the desktop does not advertise monoTools", async () => {
    const list = original["workspace.list"] as unknown as (p: never, c: never) => Record<string, unknown>;
    handlers["workspace.list"] = (p: never, c: never) => ({ ...list(p, c), monoTools: false });
    mount("/monos", { capabilities: KNOWN_CAPABILITIES.filter((name) => name !== "monoTools") });
    await screen.findAllByTestId("mono-row");
    expect(screen.queryByRole("button", { name: "New Mono" })).toBeNull();
    expect(called("mono.create")).toHaveLength(0);
  });
});

describe("denied methods (security.md section 7)", () => {
  const PAGES: Array<[string, string, string | RegExp]> = [
    ["chat", `/monos/${MONO}`, "Example Mono"],
    ["profile", `/monos/${MONO}/profile`, "Profile"],
    ["edit", `/monos/${MONO}/profile/edit`, "Edit Mono"],
    ["file", `/monos/${MONO}/profile/file/soul?mind=soul`, "Soul"],
    ["document", `/monos/${MONO}/profile/file/doc-0`, "Notes"],
    ["habit", `/monos/${MONO}/profile/habit/h1`, "Morning digest"],
    ["documents", `/monos/${MONO}/profile/documents`, "Documents"],
    ["list", "/monos", "Monos"],
  ];

  // Reset has its own entry on the profile page (ResetMono.test.tsx); no page ever deletes a Mono or saves a file from here, and none resets on load.
  it.each(PAGES)("never calls mono.reset, mono.delete or mono.saveFile from the %s page", async (name, path, heading) => {
    mount(path);
    await screen.findByRole("heading", { level: 1, name: heading });
    const reset = name === "profile" ? "" : "reset conversation|";
    expect(screen.queryByText(new RegExp(`${reset}delete mono|\\bsave\\b`, "i"))).toBeNull();
    expect(screen.queryByRole("button", { name: new RegExp(`${name === "profile" ? "" : "reset|"}delete|save`, "i") })).toBeNull();
    for (const method of ["mono.reset", "mono.delete", "mono.saveFile"]) expect(called(method)).toHaveLength(0);
  });
});
