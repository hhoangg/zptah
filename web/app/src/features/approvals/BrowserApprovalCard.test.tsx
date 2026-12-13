import type { BrowserApproval } from "@monoptah/protocol";
import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ARM_DELAY_MS } from "./ApprovalCard";
import { BROWSER_APPROVAL_MAX_BACKOFF_MS, BROWSER_APPROVAL_POLL_MS, BrowserApprovalCardView, createBrowserApprovalInterval } from "./BrowserApprovalCard";

const card = (over: Partial<BrowserApproval> = {}): BrowserApproval => ({
  id: "c1",
  monoId: "m1",
  tool: "browser_click",
  site: "example.com",
  createdMs: 1,
  expiresMs: 2,
  headline: "Mira wants to post on example.com",
  lines: ["Button: Post"],
  purpose: null,
  categories: ["post_public"],
  allowOnce: "Allow once",
  allowConversation: "Allow in this conversation",
  deny: "Don't allow",
  answerable: true,
  readOnlyReason: null,
  ...over,
});

beforeEach(() => vi.useFakeTimers({ shouldAdvanceTime: true }));
afterEach(() => vi.useRealTimers());
const arm = () => act(() => void vi.advanceTimersByTime(ARM_DELAY_MS));
const setup = () => userEvent.setup({ advanceTimers: (ms) => vi.advanceTimersByTime(ms) });

describe("BrowserApprovalCardView", () => {
  it("offers the card's three answers once armed and answers once", async () => {
    const onAnswer = vi.fn().mockResolvedValue(undefined);
    render(<BrowserApprovalCardView cards={[card()]} onAnswer={onAnswer} />);
    expect(screen.getByText("Mira wants to post on example.com")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Allow once" })).toBeDisabled();
    arm();
    const user = setup();
    await user.click(screen.getByRole("button", { name: "Allow in this conversation" }));
    await user.click(screen.getByRole("button", { name: "Allow once" }));
    expect(onAnswer).toHaveBeenCalledTimes(1);
    expect(onAnswer).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), "allowConversation");
  });

  it("shows a payment read only, with Deny only", async () => {
    const onAnswer = vi.fn().mockResolvedValue(undefined);
    render(
      <BrowserApprovalCardView
        cards={[card({ answerable: false, allowConversation: null, readOnlyReason: "A payment is approved only on the computer.", categories: ["payment"] })]}
        onAnswer={onAnswer}
      />,
    );
    expect(screen.getByTestId("browser-approval-on-computer")).toHaveTextContent("approved only on the computer");
    expect(screen.queryByRole("button", { name: "Allow once" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Allow in this conversation" })).toBeNull();
    arm();
    await setup().click(screen.getByRole("button", { name: "Don't allow" }));
    expect(onAnswer).toHaveBeenCalledWith(expect.anything(), "deny");
  });

  it("keeps every button off with a reason", () => {
    render(<BrowserApprovalCardView cards={[card()]} onAnswer={vi.fn()} disabledReason="Off here." />);
    arm();
    for (const button of screen.getAllByRole("button")) expect(button).toBeDisabled();
    expect(screen.getByText("Off here.")).toBeInTheDocument();
  });
});

describe("approval poll backoff through a real QueryClient", () => {
  afterEach(() => vi.useRealTimers());

  it("keeps doubling over consecutive failures up to the cap, and starts over after a success", async () => {
    vi.useFakeTimers();
    const client = new QueryClient();
    let failing = true;
    let calls = 0;
    const observer = new QueryObserver(client, {
      queryKey: ["approvals"],
      queryFn: async () => {
        calls += 1;
        if (failing) throw new Error("busy");
        return { cards: [] };
      },
      retry: false,
      staleTime: 0,
      refetchInterval: createBrowserApprovalInterval(),
    });
    const unsubscribe = observer.subscribe(() => undefined);
    await vi.advanceTimersByTimeAsync(0);
    expect(calls).toBe(1);
    const expectNextPollAfter = async (ms: number) => {
      const before = calls;
      await vi.advanceTimersByTimeAsync(ms - 1);
      expect(calls).toBe(before);
      await vi.advanceTimersByTimeAsync(1);
      expect(calls).toBe(before + 1);
    };
    for (const gap of [6000, 12000, 24000, BROWSER_APPROVAL_MAX_BACKOFF_MS, BROWSER_APPROVAL_MAX_BACKOFF_MS]) await expectNextPollAfter(gap);
    failing = false;
    await expectNextPollAfter(BROWSER_APPROVAL_MAX_BACKOFF_MS);
    await expectNextPollAfter(BROWSER_APPROVAL_POLL_MS);
    failing = true;
    await expectNextPollAfter(BROWSER_APPROVAL_POLL_MS);
    await expectNextPollAfter(6000);
    unsubscribe();
    client.clear();
  });
});
