import { QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createQueryClient } from "@/lib/queryClient";
import { clearLinkStores, getLinkStore } from "@/link/store";
import { CloudSettingsSection, CLOUD_FOOTNOTE, CLOUD_READ_ONLY, CLOUD_SCOPED } from "./CloudSettingsSection";
import { DesktopLinkError } from "./desktopLink";
import { createMockDesktopLink, type MockDesktopLink } from "./mockDesktopLink";

const DESKTOP = "desktop-cloud-1";
let links: MockDesktopLink[] = [];

function mount(options: { permission?: "read" | "control"; online?: boolean; scoped?: boolean } = {}) {
  const link = createMockDesktopLink({ permission: options.permission ?? "control", online: options.online });
  link.desktop.world.cloudSettings.scoped = options.scoped ?? false;
  links.push(link);
  getLinkStore(DESKTOP).setState({ permission: options.permission ?? "control" });
  render(
    <QueryClientProvider client={createQueryClient()}>
      <CloudSettingsSection id="desktop-cloud" desktopId={DESKTOP} link={link} />
    </QueryClientProvider>,
  );
  return link;
}

const calls = (link: MockDesktopLink, method: string) => link.calls.filter((call) => call.method === method);
const card = (name: string) => screen.getByRole("heading", { name }).closest("section") as HTMLElement;

beforeEach(() => {
  links = [];
});
afterEach(() => {
  cleanup();
  clearLinkStores();
  for (const link of links) link.close();
});

describe("Cloud settings", () => {
  it("lists the Docker accounts with status, expiry and what uses them", async () => {
    mount();
    const accounts = await screen.findByRole("heading", { name: "Docker accounts" });
    const section = accounts.closest("section") as HTMLElement;
    expect(within(section).getByText("alice")).toBeInTheDocument();
    expect(within(section).getByText(/Cloud Sandboxes access\. Expiry not known\. Used by: Example Alpha, sandbox box-alpha-1/)).toBeInTheDocument();
    expect(within(section).getByText(/Token revoked or expired\. Expiry not known\. Not used/)).toBeInTheDocument();
    expect(screen.getByText(/Signed in as octocat/)).toBeInTheDocument();
    expect(screen.getByText(CLOUD_FOOTNOTE)).toBeInTheDocument();
  });

  it("has no field that takes a token and no add, replace or sign-in control", async () => {
    mount();
    await screen.findByRole("heading", { name: "Docker accounts" });
    expect(document.querySelector('input[type="password"]')).toBeNull();
    for (const field of screen.queryAllByRole("textbox")) expect((field as HTMLInputElement).placeholder).not.toMatch(/token|pat|password/i);
    expect(screen.queryByRole("button", { name: /add|replace|sign in|log in|check again|token/i })).toBeNull();
  });

  it("Copy my Claude setup asks for the notice first, then turns on", async () => {
    const user = userEvent.setup();
    const link = mount();
    const toggle = await screen.findByRole("switch", { name: "Copy my Claude setup" });
    await user.click(toggle);
    const dialog = await screen.findByRole("dialog", { name: "Copy my Claude setup?" });
    expect(within(dialog).getByText(/Your MCP secrets will be copied/)).toBeInTheDocument();
    expect(calls(link, "cloudSettings.update")).toHaveLength(0);
    await user.click(within(dialog).getByRole("button", { name: "Turn on" }));
    await waitFor(() => expect(screen.getByRole("switch", { name: "Copy my Claude setup" })).toBeChecked());
    expect(calls(link, "cloudSettings.update").map((c) => c.params)).toEqual([{ copyClaudeSetup: true, acknowledgeNotice: true }]);
    // Turning it off needs no notice, and neither does turning it on again.
    await user.click(screen.getByRole("switch", { name: "Copy my Claude setup" }));
    await waitFor(() => expect(screen.getByRole("switch", { name: "Copy my Claude setup" })).not.toBeChecked());
    await user.click(screen.getByRole("switch", { name: "Copy my Claude setup" }));
    await waitFor(() => expect(screen.getByRole("switch", { name: "Copy my Claude setup" })).toBeChecked());
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("cancelling the notice changes nothing", async () => {
    const user = userEvent.setup();
    const link = mount();
    await user.click(await screen.findByRole("switch", { name: "Copy my Claude setup" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Cancel" }));
    expect(calls(link, "cloudSettings.update")).toHaveLength(0);
    expect(screen.getByRole("switch", { name: "Copy my Claude setup" })).not.toBeChecked();
  });

  it("turns the CLAUDE.md copy off", async () => {
    const user = userEvent.setup();
    const link = mount();
    const toggle = await screen.findByRole("switch", { name: "Copy my instructions (CLAUDE.md)" });
    expect(toggle).toBeChecked();
    await user.click(toggle);
    await waitFor(() => expect(screen.getByRole("switch", { name: "Copy my instructions (CLAUDE.md)" })).not.toBeChecked());
    expect(calls(link, "cloudSettings.update").map((c) => c.params)).toEqual([{ copyInstructions: false }]);
  });

  it("picks the Docker account of a project, and a project without sandbox settings cannot", async () => {
    const user = userEvent.setup();
    const link = mount();
    const alpha = (await screen.findByRole("heading", { name: "Cloud: Example Alpha" })).closest("section") as HTMLElement;
    const select = within(alpha).getByLabelText("Docker account");
    await user.selectOptions(select, "bob-ci");
    await waitFor(() => expect(link.desktop.world.cloudSettings.projects[0]?.dockerAccount).toBe("da-bob"));
    expect(calls(link, "cloudSettings.update").map((c) => c.params)).toEqual([{ projectId: "proj-alpha", dockerAccount: "da-bob" }]);
    const beta = card("Cloud: Example Beta");
    expect(within(beta).getByLabelText("Docker account")).toBeDisabled();
    expect(within(beta).getByText(/Set up this project's Docker sandbox on the desktop first/)).toBeInTheDocument();
  });

  it("changes the default backend of a project", async () => {
    const user = userEvent.setup();
    const link = mount();
    const beta = (await screen.findByRole("heading", { name: "Cloud: Example Beta" })).closest("section") as HTMLElement;
    await user.click(within(beta).getByRole("radio", { name: "Docker Sandbox" }));
    await waitFor(() => expect(link.desktop.world.cloudSettings.projects[1]?.defaultBackend).toBe("sandbox"));
  });

  it("saves the codespace settings and checks them before sending", async () => {
    const user = userEvent.setup();
    const link = mount();
    const beta = (await screen.findByRole("heading", { name: "Cloud: Example Beta" })).closest("section") as HTMLElement;
    const idle = within(beta).getByLabelText("Stop when idle (minutes)");
    await user.clear(idle);
    await user.type(idle, "2");
    await user.click(within(beta).getByRole("button", { name: "Save codespace settings" }));
    expect(await within(beta).findByText("Stop when idle must be between 5 and 240 minutes.")).toBeInTheDocument();
    expect(calls(link, "cloudSettings.update")).toHaveLength(0);

    await user.clear(idle);
    await user.type(idle, "90");
    const machine = within(beta).getByLabelText("Machine type");
    await user.clear(machine);
    await user.type(machine, "bad machine");
    await user.click(within(beta).getByRole("button", { name: "Save codespace settings" }));
    expect(await within(beta).findByText("The machine type contains invalid characters.")).toBeInTheDocument();
    expect(calls(link, "cloudSettings.update")).toHaveLength(0);

    await user.clear(machine);
    await user.type(machine, "standardLinux32gb");
    await user.click(within(beta).getByRole("button", { name: "Save codespace settings" }));
    expect(await within(beta).findByText("Saved")).toBeInTheDocument();
    expect(calls(link, "cloudSettings.update").map((c) => c.params)).toEqual([
      { projectId: "proj-beta", codespace: { baseRef: "main", devcontainerPath: ".devcontainer/devcontainer.json", machine: "standardLinux32gb", idleTimeoutMinutes: 90 } },
    ]);
  });

  it("shows the desktop's refusal text when it refuses a change", async () => {
    const user = userEvent.setup();
    const link = mount();
    const beta = (await screen.findByRole("heading", { name: "Cloud: Example Beta" })).closest("section") as HTMLElement;
    link.desktop.world.cloudSettings.projects[1]!.codespace.baseRef = "main";
    const ref = within(beta).getByLabelText("Base branch");
    await user.clear(ref);
    await user.type(ref, "feature");
    // The desktop now refuses everything of this project.
    link.desktop.world.cloudSettings.projects.splice(1, 1);
    await user.click(within(beta).getByRole("button", { name: "Save codespace settings" }));
    expect(await within(beta).findByText("Project is no longer available")).toBeInTheDocument();
  });

  describe("removing a Docker account", () => {
    async function openRemove(user: ReturnType<typeof userEvent.setup>, name = "Remove alice") {
      await user.click(await screen.findByRole("button", { name }));
      return screen.findByRole("dialog", { name: /^Remove / });
    }

    it("shows the plan, can be cancelled, and removes only after the confirmation", async () => {
      const user = userEvent.setup();
      const link = mount();
      let dialog = await openRemove(user);
      expect(await within(dialog).findByText(/1 project will be reset to no Docker account: Example Alpha\./)).toBeInTheDocument();
      expect(within(dialog).getByText(/1 sandbox still exists on the cloud: box-alpha-1\./)).toBeInTheDocument();
      expect(within(dialog).getByText("The stored token of alice is deleted.")).toBeInTheDocument();
      await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
      expect(calls(link, "cloudSettings.removeAccount")).toHaveLength(0);
      expect(link.desktop.world.cloudSettings.accounts).toHaveLength(2);

      dialog = await openRemove(user);
      await within(dialog).findByText("The stored token of alice is deleted.");
      await user.click(within(dialog).getByRole("checkbox"));
      await user.click(within(dialog).getByRole("button", { name: "Remove account" }));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      expect(calls(link, "cloudSettings.removeAccount").map((c) => (c.params as { deleteSandboxes: boolean }).deleteSandboxes)).toEqual([true]);
      await waitFor(() => expect(within(card("Docker accounts")).queryByText("alice")).toBeNull());
      expect(link.desktop.world.cloudSettings.accounts.map((a) => a.id)).toEqual(["da-bob"]);
    });

    it("shows the new plan, and removes nothing, when something appeared after the plan", async () => {
      const user = userEvent.setup();
      const link = mount();
      const dialog = await openRemove(user);
      await within(dialog).findByText("The stored token of alice is deleted.");
      link.desktop.world.cloudSettings.beforeApply = () => link.desktop.world.cloudSettings.live.get("da-alice")?.push({ name: "box-new", id: "sbx-9", state: "running" });
      await user.click(within(dialog).getByRole("checkbox"));
      await user.click(within(dialog).getByRole("button", { name: "Remove account" }));
      expect(await within(dialog).findByText(/Something changed while you were deciding/)).toBeInTheDocument();
      expect(within(dialog).getByText(/2 sandboxes still exist on the cloud: box-alpha-1, box-new\./)).toBeInTheDocument();
      expect(within(dialog).getByRole("checkbox")).not.toBeChecked();
      expect(link.desktop.world.cloudSettings.accounts).toHaveLength(2);
      // Confirming the new plan removes it.
      await user.click(within(dialog).getByRole("button", { name: "Remove account" }));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      expect(link.desktop.world.cloudSettings.accounts.map((a) => a.id)).toEqual(["da-bob"]);
    });

    it("offers no sandbox deletion when the cloud could not be listed", async () => {
      const user = userEvent.setup();
      const link = mount();
      link.desktop.world.cloudSettings.listError = "network unreachable";
      const dialog = await openRemove(user);
      expect(await within(dialog).findByText(/Could not check the cloud/)).toBeInTheDocument();
      expect(within(dialog).queryByRole("checkbox")).toBeNull();
    });
  });

  describe("a device limited to some projects", () => {
    it("is told the kit and the Docker accounts are the desktop's, and is offered no Remove button", async () => {
      mount({ scoped: true });
      expect(await screen.findByText(CLOUD_SCOPED)).toBeInTheDocument();
      expect(screen.getByRole("switch", { name: "Copy my Claude setup" })).toBeDisabled();
      expect(screen.getByRole("switch", { name: "Copy my instructions (CLAUDE.md)" })).toBeDisabled();
      expect(screen.queryByRole("button", { name: /^Remove / })).toBeNull();
      // Its own projects stay editable.
      expect(within(card("Cloud: Example Alpha")).getByLabelText("Docker account")).toBeEnabled();
    });
  });

  it("reads the list again when the read after a removal fails", async () => {
    const user = userEvent.setup();
    const link = mount();
    await screen.findByRole("button", { name: "Remove alice" });
    const original = link.call.bind(link);
    let gets = 0;
    let failing = false;
    link.call = ((method: string, params?: unknown) => {
      if (method === "cloudSettings.get") {
        gets += 1;
        if (failing) return Promise.reject(new DesktopLinkError("link dropped", "closed"));
      }
      return original(method as never, params as never);
    }) as typeof link.call;
    await user.click(screen.getByRole("button", { name: "Remove alice" }));
    const dialog = await screen.findByRole("dialog", { name: /^Remove / });
    await within(dialog).findByText("The stored token of alice is deleted.");
    failing = true;
    const before = gets;
    await user.click(within(dialog).getByRole("button", { name: "Remove account" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // The failed read did not reject unhandled, and the query was invalidated so it is read again.
    await waitFor(() => expect(gets).toBeGreaterThan(before + 1));
  });

  describe("a read-only device", () => {
    it("sees the values and cannot change any of them", async () => {
      mount({ permission: "read" });
      expect(await screen.findByText(CLOUD_READ_ONLY)).toBeInTheDocument();
      expect(screen.getByRole("switch", { name: "Copy my Claude setup" })).toBeDisabled();
      expect(screen.getByRole("switch", { name: "Copy my instructions (CLAUDE.md)" })).toBeDisabled();
      expect(screen.queryByRole("button", { name: /^Remove / })).toBeNull();
      expect(screen.queryByRole("button", { name: "Save codespace settings" })).toBeNull();
      expect(within(card("Cloud: Example Alpha")).getByLabelText("Docker account")).toBeDisabled();
      expect(within(card("Docker accounts")).getByText("alice")).toBeInTheDocument();
    });
  });

  it("says the settings need a connection when there is no link", () => {
    render(
      <QueryClientProvider client={createQueryClient()}>
        <CloudSettingsSection desktopId={DESKTOP} link={null} />
      </QueryClientProvider>,
    );
    expect(screen.getByText("Needs a connection to the desktop")).toBeInTheDocument();
  });
});
