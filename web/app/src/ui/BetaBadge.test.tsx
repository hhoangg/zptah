import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { BetaBadge } from "./BetaBadge";

describe("BetaBadge", () => {
  it("says Beta, as text a screen reader reads", () => {
    render(<BetaBadge />);
    expect(screen.getByTestId("beta-badge")).toHaveTextContent("Beta");
    expect(screen.getByText("Beta")).toBeInTheDocument();
  });

  it("takes extra classes and keeps its own", () => {
    render(<BetaBadge className="ml-1" />);
    const badge = screen.getByTestId("beta-badge");
    expect(badge).toHaveClass("ml-1");
    expect(badge).toHaveClass("shrink-0");
  });
});
