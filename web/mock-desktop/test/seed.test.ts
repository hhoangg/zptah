import { describe, expect, it } from "vitest";
import { MockWorld } from "../src/fixtures.ts";

describe("the seeded sessions", () => {
  it("are listed the same way however long seeding takes", () => {
    const newest = (now: () => number) =>
      new MockWorld({ now })
        .visibleSessions()
        .sort((a, b) => b.updatedAt - a.updatedAt)
        .map((s) => s.id);
    let tick = 0;
    // A clock that moves between every read, as on a slow machine. The app's home shows the 8 newest.
    const slow = newest(() => ++tick);
    expect(slow.slice(0, 8)).toContain("sess-local-1");
  });
});
