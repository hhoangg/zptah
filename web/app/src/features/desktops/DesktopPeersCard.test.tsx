// The "Linked desktops" card of /settings/desktops/:id: empty, pending, confirmed and revoked states, the fresh passkey
// for linking and revoking, and the claim ticket that is shown once.
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { IDBFactory } from "fake-indexeddb";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setApiTransport } from "@/features/accounts/api";
import type * as KeysModule from "@/link/keys";
import type * as PersistModule from "@/data/persist";

const webauthn = vi.hoisted(() => ({ createPasskey: vi.fn(), getPasskey: vi.fn() }));
vi.mock("@/features/accounts/webauthn", () => webauthn);
const keys = vi.hoisted(() => ({ getDeviceKeyInfo: vi.fn(), forgetDeviceKey: vi.fn() }));
vi.mock("@/link/keys", async (importOriginal) => ({ ...(await importOriginal<typeof KeysModule>()), ...keys }));
const persist = vi.hoisted(() => ({ clearPersistedCache: vi.fn() }));
vi.mock("@/data/persist", async (importOriginal) => ({ ...(await importOriginal<typeof PersistModule>()), ...persist }));

import { createFakeServer, desktop, peer, type FakeServer } from "./testServer";
import { mountApp } from "./testMount";

const ASSERTION = { status: "ok", response: { id: "cred", rawId: "cred", type: "public-key", response: {}, clientExtensionResults: {} } };
let server: FakeServer;
let restore: (() => void) | undefined;

function install(options: Parameters<typeof createFakeServer>[0] = {}) {
  server = createFakeServer({ desktops: [desktop(), desktop({ id: "d2", name: "Linux box" })], grants: { d1: [] }, ...options });
  const prefs = { enabled: true, categories: { agentFinished: true, agentInput: true, monoMessages: true }, stored: false };
  restore = setApiTransport((url, init) =>
    url.startsWith("/api/push/prefs/") ? Promise.resolve(new Response(JSON.stringify(prefs), { status: 200, headers: { "Content-Type": "application/json" } })) : server.transport(url, init),
  );
}

async function card(): Promise<HTMLElement> {
  const heading = await screen.findByRole("heading", { name: "Linked desktops" });
  return heading.closest("section") as HTMLElement;
}

beforeEach(() => {
  globalThis.indexedDB = new IDBFactory();
  persist.clearPersistedCache.mockResolvedValue(undefined);
  webauthn.getPasskey.mockResolvedValue(ASSERTION);
  keys.getDeviceKeyInfo.mockResolvedValue(null);
});
afterEach(() => {
  restore?.();
  vi.clearAllMocks();
});

describe("Linked desktops card", () => {
  it("says so when no desktop is linked", async () => {
    install();
    mountApp("/settings/desktops/d1");
    const section = await card();
    expect(await within(section).findByText("No other desktop is linked to this one yet.")).toBeInTheDocument();
    expect(within(section).getByRole("button", { name: /Allow another desktop to read this one/ })).toBeEnabled();
  });

  it("shows a pending link waiting for the claim and for the confirmation, with the revoke action", async () => {
    install({ peers: { d1: [peer({ state: "pending", permission: null, confirmedAt: null, claimable: true })] } });
    mountApp("/settings/desktops/d1");
    const section = await card();
    expect(await within(section).findByText("Linux box")).toBeInTheDocument();
    expect(within(section).getByText("Pending confirmation")).toBeInTheDocument();
    expect(within(section).getByText(/Waiting for Linux box to claim the link/)).toBeInTheDocument();
    expect(within(section).getByText("Reads this desktop")).toBeInTheDocument();
    expect(within(section).getByRole("button", { name: "Revoke the link with Linux box" })).toBeInTheDocument();
  });

  it("shows a confirmed link with its permission and no hidden claim ticket", async () => {
    install({ peers: { d1: [peer({ permission: "read" })] } });
    mountApp("/settings/desktops/d1");
    const section = await card();
    expect(await within(section).findByText("Confirmed")).toBeInTheDocument();
    expect(within(section).getByText(/Permission: Read only/)).toBeInTheDocument();
    expect(within(section).queryByTestId("peer-claim-ticket")).toBeNull();
  });

  it("shows a revoked link without a revoke action", async () => {
    install({ peers: { d1: [peer({ state: "revoked", permission: null })] } });
    mountApp("/settings/desktops/d1");
    const section = await card();
    expect(await within(section).findByText("Revoked")).toBeInTheDocument();
    expect(within(section).queryByRole("button", { name: /Revoke the link/ })).toBeNull();
  });

  it("shows the executor's view of a desktop it reads", async () => {
    install({ peers: { d1: [peer({ role: "primary", primaryDesktopId: "d1", executorDesktopId: "d2", executorName: "Linux box", primaryName: "Studio Mac" })] } });
    mountApp("/settings/desktops/d1");
    const section = await card();
    expect(await within(section).findByText("This desktop reads it")).toBeInTheDocument();
  });

  it("renders a hostile name as text only", async () => {
    install({ peers: { d1: [peer({ primaryName: "<img src=x onerror=alert(1)>" })] } });
    mountApp("/settings/desktops/d1");
    const section = await card();
    expect(await within(section).findByText("<img src=x onerror=alert(1)>")).toBeInTheDocument();
    expect(section.querySelector("img")).toBeNull();
  });

  it("links with a fresh passkey and shows the claim ticket once", async () => {
    install();
    mountApp("/settings/desktops/d1");
    const section = await card();
    await userEvent.click(await within(section).findByRole("button", { name: /Allow another desktop to read this one/ }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("combobox", { name: "Desktop that may read this one" })).toHaveValue("d2");
    await userEvent.click(within(dialog).getByRole("button", { name: "Allow" }));
    await waitFor(() => expect(server.peers.d1?.[0]?.state).toBe("pending"));
    // The route is fresh: the passkey prompt ran exactly once.
    expect(server.reauths).toBe(1);
    expect(webauthn.getPasskey).toHaveBeenCalledTimes(1);
    expect(await screen.findByTestId("peer-claim-ticket")).toHaveTextContent(server.claims[0] as string);
    await userEvent.click(screen.getByRole("button", { name: "Hide the ticket" }));
    expect(screen.queryByTestId("peer-claim-ticket")).toBeNull();
  });

  it("keeps the card unchanged and shows the soft notice when the passkey prompt is closed", async () => {
    webauthn.getPasskey.mockResolvedValue({ status: "cancelled" });
    install();
    mountApp("/settings/desktops/d1");
    const section = await card();
    await userEvent.click(await within(section).findByRole("button", { name: /Allow another desktop to read this one/ }));
    await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Allow" }));
    await waitFor(() => expect(webauthn.getPasskey).toHaveBeenCalledTimes(1));
    expect(server.peers.d1 ?? []).toHaveLength(0);
    expect(screen.queryByTestId("peer-claim-ticket")).toBeNull();
  });

  it("revokes only after a confirm dialog that names the desktop, and re-authenticates when asked", async () => {
    install({ peers: { d1: [peer()] } });
    mountApp("/settings/desktops/d1");
    const section = await card();
    await userEvent.click(await within(section).findByRole("button", { name: "Revoke the link with Linux box" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("heading", { name: "Revoke the link with Linux box?" })).toBeInTheDocument();
    expect(server.calls.some((call) => call.method === "PUT" && call.path.includes("/peers/"))).toBe(false);
    await userEvent.click(within(dialog).getByRole("button", { name: "Revoke link" }));
    await waitFor(() => expect(server.peers.d1?.[0]?.state).toBe("revoked"));
    expect(server.reauths).toBe(1);
    await waitFor(() => expect(within(section).getByText("Revoked")).toBeInTheDocument());
  });

  it("offers no link when the account has no other desktop", async () => {
    install({ desktops: [desktop()] });
    mountApp("/settings/desktops/d1");
    const section = await card();
    const row = await within(section).findByRole("button", { name: /Allow another desktop to read this one/ });
    await waitFor(() => expect(row).toHaveAttribute("aria-disabled", "true"));
  });

  describe("Move", () => {
    const three = () => [desktop(), desktop({ id: "d2", name: "Linux box" }), desktop({ id: "d3", name: "Windows PC" })];

    it("is offered only on a live link where this desktop is the executor", async () => {
      install({
        desktops: three(),
        peers: {
          d1: [
            peer({ peerId: "p-live" }),
            peer({ peerId: "p-revoked", primaryDesktopId: "d3", primaryName: "Windows PC", state: "revoked", permission: null }),
            peer({ peerId: "p-primary", role: "primary", primaryDesktopId: "d1", executorDesktopId: "d2", executorName: "Linux box", primaryName: "Studio Mac" }),
          ],
        },
      });
      mountApp("/settings/desktops/d1");
      const section = await card();
      await within(section).findAllByText("Confirmed");
      expect(within(section).getAllByRole("button", { name: /^Move the link with/ })).toHaveLength(1);
      expect(within(section).getByRole("button", { name: "Move the link with Linux box to another desktop" })).toBeInTheDocument();
    });

    it("lists only desktops that are not this one, not the current primary and not already linked", async () => {
      install({
        desktops: [...three(), desktop({ id: "d4", name: "Raspberry" })],
        peers: { d1: [peer(), peer({ peerId: "p3", primaryDesktopId: "d3", primaryName: "Windows PC" })] },
      });
      mountApp("/settings/desktops/d1");
      const section = await card();
      await userEvent.click(await within(section).findByRole("button", { name: "Move the link with Linux box to another desktop" }));
      const dialog = await screen.findByRole("dialog");
      expect(within(dialog).getByRole("heading", { name: "Move the link to another desktop?" })).toBeInTheDocument();
      expect(within(dialog).getByText(/nothing is carried over/)).toBeInTheDocument();
      expect(within(dialog).getByText(/Allow again/)).toBeInTheDocument();
      const select = within(dialog).getByRole("combobox", { name: "New desktop that may read this one" });
      expect(within(select).getAllByRole("option").map((option) => option.textContent)).toEqual(["Raspberry"]);
      expect(server.calls.some((call) => call.path.endsWith("/move"))).toBe(false);
    });

    it("moves with a fresh passkey, revokes the old link and shows the new claim ticket once", async () => {
      install({ desktops: three(), peers: { d1: [peer()] } });
      mountApp("/settings/desktops/d1");
      const section = await card();
      await userEvent.click(await within(section).findByRole("button", { name: "Move the link with Linux box to another desktop" }));
      const dialog = await screen.findByRole("dialog");
      expect(within(dialog).getByRole("combobox", { name: "New desktop that may read this one" })).toHaveValue("d3");
      await userEvent.click(within(dialog).getByRole("button", { name: "Move link" }));
      await waitFor(() => expect(server.peers.d1?.find((item) => item.primaryDesktopId === "d3")?.state).toBe("pending"));
      expect(server.peers.d1?.find((item) => item.peerId === "peer1")?.state).toBe("revoked");
      expect(server.calls.filter((call) => call.path.endsWith("/peers/peer1/move"))).toHaveLength(2);
      expect(server.reauths).toBe(1);
      expect(webauthn.getPasskey).toHaveBeenCalledTimes(1);
      expect(await screen.findByTestId("peer-claim-ticket")).toHaveTextContent(server.claims[0] as string);
      expect(screen.queryByRole("dialog")).toBeNull();
      await userEvent.click(screen.getByRole("button", { name: "Hide the ticket" }));
      expect(screen.queryByTestId("peer-claim-ticket")).toBeNull();
    });

    it("changes nothing when the passkey prompt is closed", async () => {
      webauthn.getPasskey.mockResolvedValue({ status: "cancelled" });
      install({ desktops: three(), peers: { d1: [peer()] } });
      mountApp("/settings/desktops/d1");
      const section = await card();
      await userEvent.click(await within(section).findByRole("button", { name: "Move the link with Linux box to another desktop" }));
      await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Move link" }));
      await waitFor(() => expect(webauthn.getPasskey).toHaveBeenCalledTimes(1));
      expect(server.peers.d1?.[0]?.state).toBe("confirmed");
      expect(screen.queryByTestId("peer-claim-ticket")).toBeNull();
    });

    it("shows the error and keeps the dialog open when the server refuses", async () => {
      install({ desktops: three(), peers: { d1: [peer()] } });
      server.conflicts.add("POST /api/desktops/d1/peers/peer1/move");
      mountApp("/settings/desktops/d1");
      const section = await card();
      await userEvent.click(await within(section).findByRole("button", { name: "Move the link with Linux box to another desktop" }));
      const dialog = await screen.findByRole("dialog");
      await userEvent.click(within(dialog).getByRole("button", { name: "Move link" }));
      expect(await within(dialog).findByText("That change is no longer possible, because the access was revoked.")).toBeInTheDocument();
      expect(screen.getByRole("dialog")).toBeInTheDocument();
      expect(screen.queryByTestId("peer-claim-ticket")).toBeNull();
      expect(server.peers.d1?.[0]?.state).toBe("confirmed");
    });
  });
});
