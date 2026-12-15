import { describe, expect, it } from "vitest";
import type { CatalogMono } from "./workspaceFilter";
import { monosOfProject } from "./WorkspaceNav";

const mono = (id: string, projectIds?: string[]) => ({ id, name: id, projectIds }) as unknown as CatalogMono;

describe("monosOfProject", () => {
  const monos = [mono("a", ["p1"]), mono("b", ["p2"]), mono("free", []), mono("unset")];

  it("lists every Mono for All, projectless ones included", () => {
    expect(monosOfProject(monos, null).map((m) => m.id)).toEqual(["a", "b", "free", "unset"]);
  });

  it("keeps projectless Monos under any project filter", () => {
    expect(monosOfProject(monos, "p1").map((m) => m.id)).toEqual(["a", "free", "unset"]);
    expect(monosOfProject(monos, "p3").map((m) => m.id)).toEqual(["free", "unset"]);
  });
});
