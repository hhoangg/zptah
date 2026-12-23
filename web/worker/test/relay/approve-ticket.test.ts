// Device approval tickets: a confirmed web device confirms (fresh passkey re-auth) or denies a pending device of the same
// desktop with a single-use ticket the desktop spends (security.md "Approving a device from the web"). Both routes, the
// rules of who may decide on whom, rate limit, audit rows and cleanup.
import { describe, expect, it } from "vitest";
import { cleanup as grantsCleanup } from "../../src/modules/grants/cleanup.ts";
import { sha256Hex } from "../../src/lib/crypto.ts";
import { LIMITS } from "../../src/modules/ratelimit/index.ts";
import { authedCall, loginAs } from "../support/accounts.ts";
import { env, fakeRoom, json, newAccount, pairDesktop, registerDevice, reportState, requestGrant, tokenCall, withEnv } from "./support/api-support.ts";

/** One desktop, a confirmed device (`device`) and a device that waits for confirmation (`target`). */
async function setup(permission: "read" | "control" | null = "read") {
  const roomEnv = withEnv({ ROOM: fakeRoom().namespace });
  const mine = await newAccount();
  const desktop = await pairDesktop(mine, { testEnv: roomEnv });
  const device = await registerDevice(mine, "Phone", roomEnv);
  await requestGrant(mine, desktop.desktopId, device.deviceId, roomEnv);
  if (permission) await reportState(desktop.token, device.deviceId, { state: "confirmed", permission }, roomEnv);
  const target = await registerDevice(mine, "Work PC", roomEnv);
  await requestGrant(mine, desktop.desktopId, target.deviceId, roomEnv);
  return { roomEnv, mine, desktop, device, target };
}
type Setup = Awaited<ReturnType<typeof setup>>;
type Decision = "confirm" | "deny";

const ticketPath = (desktopId: string, deviceId: string) => `/api/desktops/${desktopId}/grants/${deviceId}/approve-ticket`;
const verifyPath = (deviceId: string) => `/api/desktop/grants/${deviceId}/approve-ticket`;
const count = async (s: Setup) => (await env.DB.prepare("SELECT count(*) AS n FROM device_approve_tickets WHERE desktop_id = ?").bind(s.desktop.desktopId).first<{ n: number }>())?.n;
const code = async (res: Response) => ((await res.json()) as { code: string }).code;

const mintWith = (s: Setup, decision: Decision, session = s.mine.session, over: { deviceId?: string; targetDeviceId?: string } = {}) =>
  authedCall(session, ticketPath(s.desktop.desktopId, over.deviceId ?? s.device.deviceId), json({ targetDeviceId: over.targetDeviceId ?? s.target.deviceId, decision }), s.roomEnv);

async function mint(s: Setup, decision: Decision = "confirm"): Promise<{ ticket: string; expiresAt: number }> {
  const res = await mintWith(s, decision);
  expect(res.status).toBe(200);
  return (await res.json()) as { ticket: string; expiresAt: number };
}

const verify = (s: Setup, ticket: string, decision: Decision = "confirm", over: { deviceId?: string; targetDeviceId?: string; token?: string } = {}) =>
  tokenCall(verifyPath(over.deviceId ?? s.device.deviceId), over.token ?? s.desktop.token, json({ ticket, targetDeviceId: over.targetDeviceId ?? s.target.deviceId, decision }), s.roomEnv);

describe("POST /api/desktops/:id/grants/:deviceId/approve-ticket", () => {
  it("mints a 60 second confirm ticket for a confirmed device, stores only its SHA-256, and audits who decides on whom", async () => {
    const s = await setup();
    const { ticket, expiresAt } = await mint(s);
    expect(ticket.length).toBeGreaterThanOrEqual(40);
    const ttl = expiresAt - Math.floor(Date.now() / 1000);
    expect(ttl).toBeGreaterThan(50);
    expect(ttl).toBeLessThanOrEqual(60);
    const rows = (await env.DB.prepare("SELECT * FROM device_approve_tickets WHERE desktop_id = ?").bind(s.desktop.desktopId).all<Record<string, unknown>>()).results;
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ token_hash: await sha256Hex(ticket), user_id: s.mine.user.id, device_id: s.device.deviceId, target_device_id: s.target.deviceId, decision: "confirm", used_at: null });
    expect(JSON.stringify(rows)).not.toContain(ticket);
    const audit = await env.DB.prepare("SELECT action, target_id, meta FROM audit_log WHERE actor_user_id = ? AND action = 'device.approve.ticket'").bind(s.mine.user.id).all<{ action: string; target_id: string; meta: string }>();
    expect(audit.results).toHaveLength(1);
    expect(audit.results[0]?.target_id).toBe(s.target.deviceId);
    expect(JSON.parse(audit.results[0]?.meta ?? "{}")).toEqual({ deviceId: s.device.deviceId, targetDeviceId: s.target.deviceId, desktopId: s.desktop.desktopId, decision: "confirm" });
    expect(audit.results[0]?.meta).not.toContain(ticket);
  });

  it("lets a Read device decide too: a device confirmed with any permission may approve", async () => {
    for (const permission of ["read", "control"] as const) {
      const s = await setup(permission);
      expect((await mintWith(s, "confirm")).status, permission).toBe(200);
      expect((await mintWith(s, "deny")).status, permission).toBe(200);
    }
  });

  it("confirm is 403 fresh_required without a recent passkey re-auth and mints nothing; deny needs no re-auth", async () => {
    const s = await setup();
    const stale = await loginAs(s.mine.user.id, { fresh: false });
    const res = await mintWith(s, "confirm", stale);
    expect(res.status).toBe(403);
    expect(await code(res)).toBe("fresh_required");
    expect(await count(s)).toBe(0);
    const deny = await mintWith(s, "deny", stale);
    expect(deny.status).toBe(200);
    expect(await count(s)).toBe(1);
    expect((await env.DB.prepare("SELECT decision FROM device_approve_tickets WHERE desktop_id = ?").bind(s.desktop.desktopId).first<{ decision: string }>())?.decision).toBe("deny");
  });

  it("confirm needs a re-auth within the last minute, not just the 5 minute fresh window", async () => {
    const s = await setup();
    const now = Math.floor(Date.now() / 1000);
    const at = async (age: number) => mintWith(s, "confirm", await loginAs(s.mine.user.id, { fresh: true, now: now - age }));
    expect((await at(30)).status).toBe(200);
    const old = await at(90);
    expect(old.status).toBe(403);
    expect(await code(old)).toBe("fresh_required");
    expect((await at(250)).status).toBe(403);
    expect(await count(s)).toBe(1);
  });

  it("is 400 for a missing target, a bad decision or a malformed body", async () => {
    const s = await setup();
    for (const body of [{}, { decision: "confirm" }, { targetDeviceId: s.target.deviceId }, { targetDeviceId: s.target.deviceId, decision: "approve" }, { targetDeviceId: "", decision: "deny" }]) {
      expect((await authedCall(s.mine.session, ticketPath(s.desktop.desktopId, s.device.deviceId), json(body), s.roomEnv)).status, JSON.stringify(body)).toBe(400);
    }
    expect(await count(s)).toBe(0);
  });

  it("refuses a device that is not confirmed (pending, revoked or forgotten) with 403 forbidden", async () => {
    const pending = await setup(null);
    const res = await mintWith(pending, "deny");
    expect(res.status).toBe(403);
    expect(await code(res)).toBe("forbidden");
    expect(await count(pending)).toBe(0);

    const revoked = await setup();
    await reportState(revoked.desktop.token, revoked.device.deviceId, { state: "revoked" }, revoked.roomEnv);
    expect((await mintWith(revoked, "deny")).status).toBe(403);

    const forgotten = await setup();
    await authedCall(forgotten.mine.session, `/api/devices/${forgotten.device.deviceId}`, { method: "DELETE" }, forgotten.roomEnv);
    expect((await mintWith(forgotten, "deny")).status).toBe(403);
  });

  it("never lets a device decide on itself, even a confirmed one", async () => {
    const s = await setup();
    for (const decision of ["confirm", "deny"] as const) {
      const res = await mintWith(s, decision, s.mine.session, { targetDeviceId: s.device.deviceId });
      expect(res.status, decision).toBe(403);
      expect(await code(res)).toBe("forbidden");
    }
    // A device that is itself pending cannot approve itself either: it is not confirmed.
    const pending = await setup(null);
    expect((await mintWith(pending, "confirm", pending.mine.session, { targetDeviceId: pending.device.deviceId })).status).toBe(403);
    expect(await count(s)).toBe(0);
    expect(await count(pending)).toBe(0);
  });

  it("is 404 when the target is not waiting: confirmed, revoked, forgotten or unknown", async () => {
    const confirmed = await setup();
    await reportState(confirmed.desktop.token, confirmed.target.deviceId, { state: "confirmed", permission: "read" }, confirmed.roomEnv);
    const res = await mintWith(confirmed, "confirm");
    expect(res.status).toBe(404);
    expect(await code(res)).toBe("not_found");

    const revoked = await setup();
    await reportState(revoked.desktop.token, revoked.target.deviceId, { state: "revoked" }, revoked.roomEnv);
    expect((await mintWith(revoked, "deny")).status).toBe(404);

    const forgotten = await setup();
    await authedCall(forgotten.mine.session, `/api/devices/${forgotten.target.deviceId}`, { method: "DELETE" }, forgotten.roomEnv);
    expect((await mintWith(forgotten, "deny")).status).toBe(404);

    const unknown = await setup();
    expect((await mintWith(unknown, "deny", unknown.mine.session, { targetDeviceId: "no-such-device" })).status).toBe(404);
    expect(await count(confirmed)).toBe(0);
  });

  it("refuses another account: its desktop is 404, its device as the decider is 403, its device as the target is 404", async () => {
    const s = await setup();
    const other = await newAccount();
    // Somebody else's desktop.
    expect((await authedCall(other.session, ticketPath(s.desktop.desktopId, s.device.deviceId), json({ targetDeviceId: s.target.deviceId, decision: "deny" }), s.roomEnv)).status).toBe(404);
    // The caller's own desktop, but somebody else's confirmed device as the decider.
    const mine = await pairDesktop(other, { testEnv: s.roomEnv });
    expect((await authedCall(other.session, ticketPath(mine.desktopId, s.device.deviceId), json({ targetDeviceId: s.target.deviceId, decision: "deny" }), s.roomEnv)).status).toBe(403);
    // The caller's own confirmed device on their own desktop, deciding on somebody else's pending device.
    const own = await registerDevice(other, "Own", s.roomEnv);
    await requestGrant(other, mine.desktopId, own.deviceId, s.roomEnv);
    await reportState(mine.token, own.deviceId, { state: "confirmed", permission: "read" }, s.roomEnv);
    const cross = await authedCall(other.session, ticketPath(mine.desktopId, own.deviceId), json({ targetDeviceId: s.target.deviceId, decision: "deny" }), s.roomEnv);
    expect(cross.status).toBe(404);
    expect((await env.DB.prepare("SELECT count(*) AS n FROM device_approve_tickets WHERE user_id IN (?, ?)").bind(s.mine.user.id, other.user.id).first<{ n: number }>())?.n).toBe(0);
  });

  it("is rate limited per user: the call over the limit is 429 with Retry-After, audited once, and mints nothing", async () => {
    const s = await setup();
    const { limit } = LIMITS["approve-ticket"];
    for (let i = 0; i < limit; i++) await mint(s, "deny");
    for (let i = 0; i < 2; i++) {
      const res = await mintWith(s, "deny");
      expect(res.status).toBe(429);
      expect(await code(res)).toBe("rate_limited");
      expect(Number(res.headers.get("Retry-After"))).toBeGreaterThanOrEqual(1);
    }
    expect(await count(s)).toBe(limit);
    const breaches = await env.DB.prepare("SELECT meta FROM audit_log WHERE actor_user_id = ? AND action = 'ratelimit.breach'").bind(s.mine.user.id).all<{ meta: string }>();
    expect(breaches.results).toHaveLength(1);
    expect(breaches.results[0]?.meta).toContain("approve-ticket");
  });
});

describe("POST /api/desktop/grants/:deviceId/approve-ticket", () => {
  it("accepts a ticket once: 200, then 404 for the same ticket, and audits the consumption by the desktop", async () => {
    const s = await setup();
    const { ticket } = await mint(s);
    expect((await verify(s, ticket)).status).toBe(200);
    expect((await env.DB.prepare("SELECT used_at FROM device_approve_tickets WHERE desktop_id = ?").bind(s.desktop.desktopId).first<{ used_at: number }>())?.used_at).toBeGreaterThan(0);
    const again = await verify(s, ticket);
    expect(again.status).toBe(404);
    expect(await code(again)).toBe("not_found");
    const consumed = await env.DB.prepare("SELECT meta FROM audit_log WHERE action = 'device.approve.ticket.consumed' AND actor_kind = 'desktop' AND actor_user_id = ?").bind(s.mine.user.id).all<{ meta: string }>();
    expect(consumed.results).toHaveLength(1);
    expect(JSON.parse(consumed.results[0]?.meta ?? "{}")).toEqual({ deviceId: s.device.deviceId, targetDeviceId: s.target.deviceId, desktopId: s.desktop.desktopId, decision: "confirm" });
    expect(consumed.results[0]?.meta).not.toContain(ticket);
  });

  it("is bound to the decision: a deny ticket never confirms and a confirm ticket never denies", async () => {
    const s = await setup();
    const deny = await mint(s, "deny");
    expect((await verify(s, deny.ticket, "confirm")).status).toBe(404);
    const confirm = await mint(s, "confirm");
    expect((await verify(s, confirm.ticket, "deny")).status).toBe(404);
    // The refused tries did not spend either ticket.
    expect((await verify(s, deny.ticket, "deny")).status).toBe(200);
    expect((await verify(s, confirm.ticket, "confirm")).status).toBe(200);
  });

  it("is bound to the desktop, the deciding device and the pending device it was made for", async () => {
    const s = await setup();
    const { ticket } = await mint(s);
    const second = await pairDesktop(s.mine, { testEnv: s.roomEnv });
    expect((await verify(s, ticket, "confirm", { token: second.token })).status).toBe(404);
    const otherDevice = await registerDevice(s.mine, "Other", s.roomEnv);
    expect((await verify(s, ticket, "confirm", { deviceId: otherDevice.deviceId })).status).toBe(404);
    expect((await verify(s, ticket, "confirm", { targetDeviceId: otherDevice.deviceId })).status).toBe(404);
    expect((await verify(s, ticket)).status).toBe(200);
  });

  it("refuses a ticket once the deciding device is revoked or forgotten, or the target is no longer pending", async () => {
    const revoked = await setup();
    const a = await mint(revoked);
    await reportState(revoked.desktop.token, revoked.device.deviceId, { state: "revoked" }, revoked.roomEnv);
    expect((await verify(revoked, a.ticket)).status).toBe(404);

    const forgotten = await setup();
    const b = await mint(forgotten);
    await authedCall(forgotten.mine.session, `/api/devices/${forgotten.device.deviceId}`, { method: "DELETE" }, forgotten.roomEnv);
    expect((await verify(forgotten, b.ticket)).status).toBe(404);

    for (const change of [{ state: "confirmed", permission: "read" }, { state: "revoked" }] as const) {
      const s = await setup();
      const c = await mint(s);
      await reportState(s.desktop.token, s.target.deviceId, change, s.roomEnv);
      expect((await verify(s, c.ticket)).status, JSON.stringify(change)).toBe(404);
      expect((await env.DB.prepare("SELECT used_at FROM device_approve_tickets WHERE desktop_id = ?").bind(s.desktop.desktopId).first<{ used_at: number | null }>())?.used_at).toBeNull();
    }
  });

  it("only one of two concurrent verifications succeeds", async () => {
    const s = await setup();
    const { ticket } = await mint(s);
    const statuses = (await Promise.all([verify(s, ticket), verify(s, ticket)])).map((r) => r.status).sort();
    expect(statuses).toEqual([200, 404]);
  });

  it("refuses an expired ticket", async () => {
    const s = await setup();
    const { ticket } = await mint(s);
    await env.DB.prepare("UPDATE device_approve_tickets SET expires_at = ? WHERE desktop_id = ?").bind(Math.floor(Date.now() / 1000) - 1, s.desktop.desktopId).run();
    expect((await verify(s, ticket)).status).toBe(404);
  });

  it("is not interchangeable with a selection, reset or browser ticket", async () => {
    const s = await setup("control");
    const base = `/api/desktops/${s.desktop.desktopId}/grants/${s.device.deviceId}`;
    for (const [route, body] of [["selection-ticket", {}], ["mono-reset-ticket", { monoId: "mono-1" }], ["mono-browser-ticket", { monoId: "mono-1" }]] as const) {
      const res = await authedCall(s.mine.session, `${base}/${route}`, json(body), s.roomEnv);
      expect(res.status, route).toBe(200);
      const { ticket } = (await res.json()) as { ticket: string };
      expect((await verify(s, ticket)).status, route).toBe(404);
    }
  });

  it("refuses an unknown ticket, a bad body and a missing or non-desktop credential, without auditing", async () => {
    const s = await setup();
    expect((await verify(s, "not-a-ticket")).status).toBe(404);
    expect((await tokenCall(verifyPath(s.device.deviceId), s.desktop.token, json({ ticket: "x" }), s.roomEnv)).status).toBe(400);
    expect((await tokenCall(verifyPath(s.device.deviceId), null, json({ ticket: "x", targetDeviceId: s.target.deviceId, decision: "confirm" }), s.roomEnv)).status).toBe(401);
    const { ticket } = await mint(s);
    const viaSession = await authedCall(s.mine.session, verifyPath(s.device.deviceId), json({ ticket, targetDeviceId: s.target.deviceId, decision: "confirm" }), s.roomEnv);
    expect(viaSession.status).toBe(401);
    const consumed = await env.DB.prepare("SELECT 1 FROM audit_log WHERE action = 'device.approve.ticket.consumed' AND actor_user_id = ?").bind(s.mine.user.id).all();
    expect(consumed.results).toHaveLength(0);
  });
});

describe("device approval ticket cleanup", () => {
  it("removes tickets that expired more than an hour ago, used or not, and keeps recent ones", async () => {
    const s = await setup();
    const now = Math.floor(Date.now() / 1000);
    const insert = (hash: string, expiresAt: number, usedAt: number | null) =>
      env.DB.prepare("INSERT INTO device_approve_tickets (token_hash, user_id, desktop_id, device_id, target_device_id, decision, created_at, expires_at, used_at) VALUES (?, ?, ?, ?, ?, 'deny', 1, ?, ?)").bind(hash, s.mine.user.id, s.desktop.desktopId, s.device.deviceId, s.target.deviceId, expiresAt, usedAt);
    await env.DB.batch([insert("old-unused", now - 7200, null), insert("old-used", now - 7200, now - 7300), insert("recent", now - 60, null), insert("live", now + 100, null)]);
    await grantsCleanup(env, now);
    const left = (await env.DB.prepare("SELECT token_hash FROM device_approve_tickets WHERE user_id = ? ORDER BY token_hash").bind(s.mine.user.id).all<{ token_hash: string }>()).results.map((r) => r.token_hash);
    expect(left).toEqual(["live", "recent"]);
  });
});
