import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { UnsentNotice } from "./UnsentNotice";

it("says that a message did not go out and why, and can be dismissed", async () => {
  const dismiss = vi.fn();
  const { rerender } = render(<UnsentNotice unsent={{ commandId: "x", code: "not_loaded" }} onDismiss={dismiss} />);
  expect(screen.getByRole("alert").textContent).toMatch(/did not go out.*running and costs money/);
  await userEvent.click(screen.getByRole("button", { name: "Dismiss" }));
  expect(dismiss).toHaveBeenCalledOnce();
  rerender(<UnsentNotice unsent={null} onDismiss={dismiss} />);
  expect(screen.queryByTestId("unsent-notice")).toBeNull();
});
