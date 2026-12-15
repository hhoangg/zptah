// The Autonomy group of Edit Mono: a device may only lower a Mono's autonomy, so higher levels are disabled and every
// pick sends a lowering `mono.update` `autonomy` change. The hard rules are listed as text.
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MonoProfileResultSchema, type MonoAutonomy } from "@monoptah/protocol";
import { describe, expect, it, vi } from "vitest";
import { AutonomyGroup } from "./MonoRemoteSettings";

const AUTONOMY: MonoAutonomy = {
  level: "propose",
  classes: [
    { id: "sessions", label: "Coding sessions", hint: "Start sessions.", level: "act", own: true },
    { id: "terminals", label: "Terminals", hint: "Run commands.", level: "propose", own: false },
  ],
  tasks: [{ name: "VPS upgrades", level: "propose" }],
  hardRules: [
    { id: "never-merge", title: "Never merge a pull request.", enforced: "Asks first." },
    { id: "payments-ask", title: "Payments always ask.", enforced: "In the browser." },
  ],
  levels: [
    { id: "observe", label: "Observe", hint: "Reads only." },
    { id: "propose", label: "Propose", hint: "Asks first." },
    { id: "act", label: "Act", hint: "Does it." },
  ],
};

describe("AutonomyGroup", () => {
  it("offers only lower levels and sends a lowering change", async () => {
    const save = vi.fn();
    render(<AutonomyGroup autonomy={AUTONOMY} save={save} />);
    const level = screen.getByRole("radiogroup", { name: "Level" });
    expect(within(level).getByRole("radio", { name: /Level: Act/ })).toBeDisabled();
    expect(within(level).getByRole("radio", { name: "Level: Propose" })).toHaveAttribute("aria-checked", "true");
    await userEvent.click(within(level).getByRole("radio", { name: "Level: Observe" }));
    expect(save).toHaveBeenLastCalledWith({ autonomy: { level: "observe" } }, expect.anything());

    const terminals = screen.getByRole("radiogroup", { name: "Terminals" });
    expect(within(terminals).getByRole("radio", { name: /Terminals: Act/ })).toBeDisabled();
    await userEvent.click(within(terminals).getByRole("radio", { name: "Terminals: Observe" }));
    expect(save).toHaveBeenLastCalledWith({ autonomy: { classes: { terminals: "observe" } } }, expect.anything());

    const task = screen.getByRole("radiogroup", { name: "Task VPS upgrades" });
    await userEvent.click(within(task).getByRole("radio", { name: "Task VPS upgrades: Observe" }));
    expect(save).toHaveBeenLastCalledWith({ autonomy: { tasks: [{ name: "VPS upgrades", level: "observe" }] } }, expect.anything());
  });

  it("lists every hard rule as text", () => {
    render(<AutonomyGroup autonomy={AUTONOMY} save={vi.fn()} />);
    const rules = screen.getByTestId("mono-hard-rules");
    expect(within(rules).getByText("Never merge a pull request.")).toBeInTheDocument();
    expect(within(rules).getByText("Payments always ask.")).toBeInTheDocument();
    expect(within(rules).queryByRole("button")).toBeNull();
  });

  it("reads a malformed autonomy block as absent", () => {
    expect(MonoProfileResultSchema.parse({ autonomy: { level: "full" } }).autonomy).toBeUndefined();
    expect(MonoProfileResultSchema.parse({ autonomy: AUTONOMY }).autonomy?.level).toBe("propose");
  });
});
