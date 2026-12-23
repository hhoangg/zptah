import { describe, expect, it } from "vitest";
import { MockWorld } from "../src/index.ts";
import { setup } from "./harness.ts";

const withWorld = (world: MockWorld) => ({ desktop: { world } });

/** No token, PAT or password-looking text may appear anywhere in a result. */
function expectNoSecrets(value: unknown): void {
  const text = JSON.stringify(value);
  expect(text).not.toMatch(/dckr_pat_|ghp_|github_pat_|"token"|"pat"|"password"|"secret"/i);
}

describe("cloudSettings.get", () => {
  it("lists accounts without any token data, and the projects' cloud settings", async () => {
    const { client } = await setup();
    const state = await client.call("cloudSettings.get");
    expectNoSecrets(state);
    expect(state.dockerAccounts.map((a) => a.dockerId)).toEqual(["alice", "bob-ci"]);
    expect(state.dockerAccounts[0]).toMatchObject({ status: "valid", expiresAt: null, usedBy: ["Example Alpha", "sandbox box-alpha-1"] });
    expect(state.projects.find((p) => p.projectId === "proj-beta")).toMatchObject({ sandboxConfigured: false, dockerAccount: null });
    expect(state.codespaceIdleMinutes).toEqual({ min: 5, max: 240 });
    expect(state.github).toMatchObject({ signedIn: true });
  });

  it("a read-only device may read it but not change it", async () => {
    const { client } = await setup({ permission: "read" });
    expect((await client.request("cloudSettings.get", {})).ok).toBe(true);
    expect(await client.request("cloudSettings.update", { copyInstructions: false })).toMatchObject({ ok: false, code: "read_only" });
    expect(await client.request("cloudSettings.removePlan", { accountId: "da-bob" })).toMatchObject({ ok: false, code: "read_only" });
  });
});

describe("cloudSettings.update", () => {
  it("refuses every key outside the allow-list with forbidden and changes nothing", async () => {
    const world = new MockWorld();
    const { client } = await setup(withWorld(world));
    for (const params of [
      { token: "x" },
      { pat: "x" },
      { dockerId: "carol" },
      { password: "x" },
      { projectId: "proj-alpha", credentialId: "c1" },
      { projectId: "proj-alpha", codespace: { token: "x" } },
      { projectId: "proj-alpha", codespace: { machine: "dckr_pat_abcdef" } },
    ]) {
      expect(await client.request("cloudSettings.update", params), JSON.stringify(params)).toMatchObject({ ok: false, code: "forbidden" });
    }
    expect(world.cloudSettings.audit).toEqual([]);
    expect(world.cloudSettings.accounts).toHaveLength(2);
  });

  it("the notice must be accepted before Copy my Claude setup turns on", async () => {
    const world = new MockWorld();
    const { client } = await setup(withWorld(world));
    expect(await client.request("cloudSettings.update", { copyClaudeSetup: true })).toMatchObject({ ok: false });
    expect(world.cloudSettings.copyEnabled).toBe(false);
    const on = await client.call("cloudSettings.update", { copyClaudeSetup: true, acknowledgeNotice: true });
    expect(on.copyClaudeSetup).toMatchObject({ enabled: true, noticeAccepted: true });
    const off = await client.call("cloudSettings.update", { copyClaudeSetup: false });
    expect(off.copyClaudeSetup.enabled).toBe(false);
    expect((await client.call("cloudSettings.update", { copyClaudeSetup: true })).copyClaudeSetup.enabled).toBe(true);
  });

  it("picks the Docker account of a project that has sandbox settings, and refuses one that has none", async () => {
    const { client } = await setup();
    const picked = await client.call("cloudSettings.update", { projectId: "proj-alpha", dockerAccount: "da-bob" });
    expect(picked.projects.find((p) => p.projectId === "proj-alpha")?.dockerAccount).toBe("da-bob");
    expect(await client.request("cloudSettings.update", { projectId: "proj-beta", dockerAccount: "da-bob" })).toMatchObject({ ok: false });
    expect(await client.request("cloudSettings.update", { projectId: "proj-alpha", dockerAccount: "da-nope" })).toMatchObject({ ok: false });
  });

  it("edits the codespace settings and validates them", async () => {
    const { client } = await setup();
    const saved = await client.call("cloudSettings.update", { projectId: "proj-beta", codespace: { machine: "standardLinux32gb", idleTimeoutMinutes: 90, baseRef: " dev " } });
    expect(saved.projects.find((p) => p.projectId === "proj-beta")?.codespace).toMatchObject({ machine: "standardLinux32gb", idleTimeoutMinutes: 90, baseRef: "dev" });
    expect(await client.request("cloudSettings.update", { projectId: "proj-beta", codespace: { idleTimeoutMinutes: 1 } })).toMatchObject({ ok: false });
    expect(await client.request("cloudSettings.update", { projectId: "proj-beta", codespace: { machine: "bad machine!" } })).toMatchObject({ ok: false });
    expect(await client.request("cloudSettings.update", { projectId: "proj-beta", codespace: { devcontainerPath: "/etc/x" } })).toMatchObject({ ok: false });
    expect(await client.request("cloudSettings.update", { projectId: "nope", defaultBackend: "sandbox" })).toMatchObject({ ok: false });
  });
});

describe("removing a Docker account", () => {
  it("plans first, shows the consequences and applies only that plan", async () => {
    const world = new MockWorld();
    const { client } = await setup(withWorld(world));
    const plan = await client.call("cloudSettings.removePlan", { accountId: "da-alice" });
    expectNoSecrets(plan);
    expect(plan).toMatchObject({ dockerId: "alice", projects: ["Example Alpha"], live: [{ name: "box-alpha-1" }] });
    expect(plan.lines.at(-1)).toBe("The stored token of alice is deleted.");
    expect(world.cloudSettings.accounts).toHaveLength(2);
    expect(await client.request("cloudSettings.removeAccount", { accountId: "da-alice", planId: "other", deleteSandboxes: false })).toMatchObject({ ok: false });
    const done = await client.call("cloudSettings.removeAccount", { accountId: "da-alice", planId: plan.planId, deleteSandboxes: true });
    expect(done).toMatchObject({ outcome: "done", deleted: ["box-alpha-1"], projectsReset: 1 });
    const state = await client.call("cloudSettings.get");
    expect(state.dockerAccounts.map((a) => a.id)).toEqual(["da-bob"]);
    expect(state.projects.find((p) => p.projectId === "proj-alpha")?.dockerAccount).toBeNull();
  });

  it("answers changed, and changes nothing, when something new appeared after the plan", async () => {
    const world = new MockWorld();
    const { client } = await setup(withWorld(world));
    const plan = await client.call("cloudSettings.removePlan", { accountId: "da-alice" });
    world.cloudSettings.beforeApply = () => world.cloudSettings.live.get("da-alice")?.push({ name: "box-new", id: "sbx-9", state: "running" });
    const answer = await client.call("cloudSettings.removeAccount", { accountId: "da-alice", planId: plan.planId, deleteSandboxes: true });
    expect(answer.outcome).toBe("changed");
    if (answer.outcome === "changed") {
      expect(answer.plan.live.map((s) => s.name)).toEqual(["box-alpha-1", "box-new"]);
      expect(answer.plan.planId).not.toBe(plan.planId);
    }
    expect(world.cloudSettings.accounts).toHaveLength(2);
  });

  it("a cloud that cannot be listed gives an unchecked plan, and deleting sandboxes is then refused", async () => {
    const world = new MockWorld();
    world.cloudSettings.listError = "network unreachable";
    const { client } = await setup(withWorld(world));
    const plan = await client.call("cloudSettings.removePlan", { accountId: "da-alice" });
    expect(plan).toMatchObject({ live: [], unchecked: ["box-alpha-1"], checkError: "network unreachable" });
    expect(await client.request("cloudSettings.removeAccount", { accountId: "da-alice", planId: plan.planId, deleteSandboxes: true })).toMatchObject({ ok: false });
    expect(world.cloudSettings.accounts).toHaveLength(2);
  });
});
