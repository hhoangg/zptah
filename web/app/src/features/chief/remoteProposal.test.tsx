// A proposal made for another desktop of the account (multi-desktop Chief) is read only on the web.
import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ChiefProposalSchema } from "@monoptah/protocol";
import { ProposalCard } from "./ChiefCards";
import { isRemoteProposal } from "./chief";

const BASE = {
  id: "p_0000abcd",
  createdAt: 1_700_000_000,
  route: { type: "viaMono", monoId: "m1", monoName: "Ada" },
  sessionTitle: "Tests",
  project: "app",
  instruction: "Run the tests",
  notes: [],
  state: "awaitingOwner",
  open: true,
  kind: "send",
};

const noop = () => Promise.resolve();

function renderCard(extra: Record<string, unknown>, canSend = true) {
  const proposal = ChiefProposalSchema.parse({ ...BASE, ...extra });
  render(<ProposalCard proposal={proposal} canControl canSend={canSend} onSend={noop} onEdit={noop} onCancel={noop} />);
  return proposal;
}

describe("remote proposals on the web", () => {
  it("tells a remote proposal from a local one, by a desktopId on the proposal or on its route", () => {
    expect(isRemoteProposal(ChiefProposalSchema.parse(BASE))).toBe(false);
    expect(isRemoteProposal(ChiefProposalSchema.parse({ ...BASE, desktopId: "d2" }))).toBe(true);
    expect(isRemoteProposal(ChiefProposalSchema.parse({ ...BASE, route: { ...BASE.route, desktopId: "d2" } }))).toBe(true);
    expect(isRemoteProposal(ChiefProposalSchema.parse({ ...BASE, desktopId: "" }))).toBe(false);
  });

  it("shows no Send, Edit or Cancel and says to confirm on the primary desktop, even for a Control device with Send on", () => {
    renderCard({ desktopId: "d2" });
    expect(screen.getByTestId("chief-confirm-desktop")).toHaveTextContent("Confirm on the primary desktop");
    expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
    expect(screen.getByText("Run the tests")).toBeInTheDocument();
  });

  it("keeps a local proposal as it was: Send, Edit and Cancel", () => {
    renderCard({});
    expect(screen.getByRole("button", { name: "Send" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Edit" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeEnabled();
    expect(screen.queryByTestId("chief-confirm-desktop")).toBeNull();
  });
});
