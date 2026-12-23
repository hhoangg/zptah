// The footer health chip: its text, the warning state, the detail list with the owning session, and its absence
// without the capability or without a reading.
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import type { HostHealth } from "@monoptah/protocol";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const h = vi.hoisted(() => ({ enabled: true, data: undefined as HostHealth | undefined }));
vi.mock("./useHostHealth", () => ({ useHostHealth: () => ({ enabled: h.enabled, data: h.data }) }));
vi.mock("@/data", () => ({ useCatalog: () => ({ data: { sessions: [{ id: "s1", title: "Fix the build" }] } }) }));
vi.mock("@tanstack/react-router", () => ({
  Link: ({ to, params, children, className }: { to: string; params: { desktopId: string; sessionId: string }; children: ReactNode; className?: string }) => (
    <a href={to.replace("$desktopId", params.desktopId).replace("$sessionId", params.sessionId)} className={className}>
      {children}
    </a>
  ),
}));
vi.mock("@/ui/useMediaQuery", () => ({ useMediaQuery: () => true }));

import { HostHealthChip } from "./HostHealthChip";

const reading: HostHealth = {
  cpuPercent: 91.2,
  memory: { usedBytes: 12_000_000_000, totalBytes: 16_000_000_000 },
  load: [3.5, 2.25, 1],
  highUsage: { active: false, reasons: [] },
  processes: [
    { pid: 10, name: "cargo", sessionId: "s1", cpuPercent: 180.4, memoryBytes: 900_000_000, agent: false },
    { pid: 11, name: "claude", sessionId: "gone", cpuPercent: 6, memoryBytes: 300_000_000, agent: true },
  ],
  intervalMs: 3000,
};

beforeEach(() => {
  h.enabled = true;
  h.data = reading;
});
afterEach(cleanup);

describe("the footer health chip", () => {
  it("shows CPU and memory, and no warning while usage is not sustained", () => {
    render(<HostHealthChip desktopId="d1" />);
    const chip = screen.getByTestId("health-chip");
    expect(chip).toHaveTextContent("CPU 91% · RAM 75%");
    expect(chip).toHaveAttribute("data-state", "ok");
  });

  it("turns to a warning with the reason while high usage lasts", () => {
    h.data = { ...reading, highUsage: { active: true, reasons: ["cpu"] } };
    render(<HostHealthChip desktopId="d1" />);
    const chip = screen.getByTestId("health-chip");
    expect(chip).toHaveAttribute("data-state", "high");
    expect(chip).toHaveTextContent("High CPU usage");
  });

  it("is not there without the capability or before the first reading", () => {
    h.enabled = false;
    const { rerender } = render(<HostHealthChip desktopId="d1" />);
    expect(screen.queryByTestId("health-chip")).toBeNull();
    h.enabled = true;
    h.data = undefined;
    rerender(<HostHealthChip desktopId="d1" />);
    expect(screen.queryByTestId("health-chip")).toBeNull();
  });

  it("lists the heavy processes with the session that owns each, and offers no way to stop one", async () => {
    render(<HostHealthChip desktopId="d1" />);
    await userEvent.click(screen.getByTestId("health-chip"));
    const details = await screen.findByTestId("health-details");
    expect(details).toHaveTextContent("12 GB of 16 GB (75%)");
    expect(details).toHaveTextContent("3.50 2.25 1.00");
    const [build, agent] = within(details).getAllByTestId("health-process");
    expect(build).toHaveTextContent("cargo");
    expect(within(build as HTMLElement).getByRole("link", { name: "Fix the build" })).toHaveAttribute("href", "/d/d1/s/s1");
    expect(build).toHaveTextContent("180% CPU");
    expect(agent).toHaveTextContent("agent");
    expect(within(agent as HTMLElement).getByRole("link", { name: "A session" })).toHaveAttribute("href", "/d/d1/s/gone");
    expect(within(details).queryByRole("button", { name: /stop|kill/i })).toBeNull();
  });

  it("says so when nothing heavy runs, and shows missing numbers as not available", async () => {
    h.data = { ...reading, cpuPercent: null, memory: null, load: null, processes: [] };
    render(<HostHealthChip desktopId="d1" />);
    await userEvent.click(screen.getByTestId("health-chip"));
    const details = await screen.findByTestId("health-details");
    expect(details).toHaveTextContent("No session is running anything heavy.");
    expect(details).toHaveTextContent("Not available");
  });
});
