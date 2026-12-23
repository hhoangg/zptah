import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { contextMeter } from "./contextMeter";
import { ContextMeterMenu, type ContextMeterMenuProps } from "./ContextMeterMenu";

beforeAll(() => {
  // Radix menus use pointer capture and scrollIntoView, which jsdom lacks.
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => {};
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
});

const card = { contextUsed: 351_000, contextWindow: 1_000_000, contextThreshold: 400_000, compactWindow: "standard", compactWindowOverride: null } as const;

function setup(overrides: Partial<ContextMeterMenuProps> = {}, fields: Parameters<typeof contextMeter>[0] = card) {
  const props: ContextMeterMenuProps = {
    meter: contextMeter(fields)!,
    compactReason: null,
    handoffReason: null,
    windowReason: null,
    pending: null,
    onCompact: vi.fn(),
    onHandoff: vi.fn(),
    onPickWindow: vi.fn(),
    ...overrides,
  };
  render(<ContextMeterMenu {...props} />);
  return props;
}

const open = async (user: ReturnType<typeof userEvent.setup>) => {
  await user.click(screen.getByRole("button", { name: /^Context: / }));
  return screen.findByRole("menu");
};

describe("the trigger", () => {
  it("shows the percentage of the compact point and says the exact count", () => {
    setup();
    const trigger = screen.getByRole("button", { name: "Context: 351K / 400K before compact · max 1M" });
    expect(trigger).toHaveTextContent("88%");
    expect(trigger).toHaveAttribute("data-level", "warn");
    // Amber above 80 percent.
    expect(within(trigger).getByText("88%")).toHaveClass("text-caution");
  });

  it("is neutral below the warning level", () => {
    setup({}, { ...card, contextUsed: 100_000 });
    const trigger = screen.getByRole("button", { name: /^Context: / });
    expect(trigger).toHaveAttribute("data-level", "roomy");
    expect(within(trigger).getByText("25%")).not.toHaveClass("text-caution");
  });
});

describe("a Mono conversation", () => {
  it("offers Compact now and the window, but not New session with summary", async () => {
    setup({ showHandoff: false });
    const menu = await open(userEvent.setup());
    expect(within(menu).getByTestId("context-compact")).toBeInTheDocument();
    expect(within(menu).queryByTestId("context-handoff")).toBeNull();
    expect(within(menu).queryByText("New session with summary")).toBeNull();
  });

  it("keeps New session with summary for a normal session", async () => {
    setup();
    const menu = await open(userEvent.setup());
    expect(within(menu).getByTestId("context-handoff")).toBeInTheDocument();
  });
});

describe("the menu", () => {
  it("draws the bar over the whole window with a tick at the compact point", async () => {
    setup();
    const user = userEvent.setup();
    const menu = await open(user);
    expect(within(menu).getByTestId("context-detail")).toHaveTextContent("351K / 400K before compact · max 1M");
    const bar = within(menu).getByRole("meter", { name: "Context used" });
    expect(bar).toHaveAttribute("data-level", "warn");
    expect(bar).toHaveAttribute("aria-valuenow", "351000");
    expect(bar).toHaveAttribute("aria-valuemax", "1000000");
    expect(within(menu).getByTestId("context-fill")).toHaveStyle({ width: "35.1%" });
    expect(within(menu).getByTestId("context-fill")).toHaveClass("bg-caution");
    expect(within(menu).getByTestId("context-tick")).toHaveStyle({ left: "40%" });
    expect(within(menu).getByTestId("context-hint")).toHaveTextContent(/Compact it now/);
  });

  it("says there is plenty of room, and draws no tick without an earlier compact point", async () => {
    setup({}, { contextUsed: 10_000, contextWindow: 272_000, contextThreshold: 272_000 });
    const user = userEvent.setup();
    const menu = await open(user);
    expect(within(menu).getByTestId("context-hint")).toHaveTextContent("You have plenty of room.");
    expect(within(menu).queryByTestId("context-tick")).toBeNull();
    expect(within(menu).getByTestId("context-detail")).toHaveTextContent("10K / 272K tokens");
    // Another harness takes no window choice.
    expect(within(menu).queryByRole("menuitemradio")).toBeNull();
  });

  it("runs Compact now and New session with summary", async () => {
    const user = userEvent.setup();
    const props = setup();
    await user.click(within(await open(user)).getByTestId("context-compact"));
    expect(props.onCompact).toHaveBeenCalledTimes(1);
    const menu = await open(user);
    await user.click(within(menu).getByTestId("context-handoff"));
    expect(props.onHandoff).toHaveBeenCalledTimes(1);
  });

  it("disables an action with its reason in view", async () => {
    const user = userEvent.setup();
    const props = setup({ compactReason: "Wait for the current turn to finish.", handoffReason: "Ask for control to do this." });
    const menu = await open(user);
    const compact = within(menu).getByTestId("context-compact");
    expect(compact).toHaveAttribute("aria-disabled", "true");
    expect(compact).toHaveAccessibleDescription("Wait for the current turn to finish.");
    expect(within(menu).getByTestId("context-compact-reason")).toHaveTextContent("Wait for the current turn to finish.");
    expect(within(menu).getByTestId("context-handoff")).toHaveAttribute("aria-disabled", "true");
    expect(within(menu).getByTestId("context-handoff-reason")).toHaveTextContent("Ask for control to do this.");
    await user.click(compact);
    expect(props.onCompact).not.toHaveBeenCalled();
  });

  it("offers 400K and 1M with the session's choice checked, and reports another pick", async () => {
    const user = userEvent.setup();
    const props = setup();
    const menu = await open(user);
    const [standard, full] = within(menu).getAllByRole("menuitemradio");
    expect(standard).toHaveTextContent("400K");
    expect(standard).toHaveAttribute("aria-checked", "true");
    expect(full).toHaveTextContent("1M");
    expect(full).toHaveAttribute("aria-checked", "false");
    expect(within(menu).getByTestId("context-window-note")).toHaveTextContent("The app's default");
    await user.click(full!);
    expect(props.onPickWindow).toHaveBeenCalledWith("full");
  });

  it("does not report the choice that is already on, and notes a pick of the session's own", async () => {
    const user = userEvent.setup();
    const props = setup({}, { ...card, contextThreshold: 1_000_000, compactWindow: "full", compactWindowOverride: "full" });
    const menu = await open(user);
    expect(within(menu).getAllByRole("menuitemradio")[1]).toHaveAttribute("aria-checked", "true");
    expect(within(menu).getByTestId("context-window-note")).toHaveTextContent("Set for this session");
    await user.click(within(menu).getAllByRole("menuitemradio")[1]!);
    expect(props.onPickWindow).not.toHaveBeenCalled();
  });

  it("locks the window choice with its reason on a read-only device", async () => {
    const user = userEvent.setup();
    const props = setup({ windowReason: "Ask for control to do this." });
    const menu = await open(user);
    for (const item of within(menu).getAllByRole("menuitemradio")) expect(item).toHaveAttribute("aria-disabled", "true");
    expect(within(menu).getByTestId("context-window-note")).toHaveTextContent("Ask for control");
    await user.click(within(menu).getAllByRole("menuitemradio")[1]!);
    expect(props.onPickWindow).not.toHaveBeenCalled();
  });

  it("shows the action in flight and blocks the others", async () => {
    const user = userEvent.setup();
    setup({ pending: "compact" });
    const menu = await open(user);
    expect(within(menu).getByTestId("context-compact")).toHaveTextContent("Compacting…");
    expect(within(menu).getByTestId("context-handoff")).toHaveAttribute("aria-disabled", "true");
  });
});
