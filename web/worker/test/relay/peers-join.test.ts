// Peer join (multi-desktop Chief): the one indexed join lookup, the upgrade route `/relay/peer/:executorId` and the tokens
// that must not open it (or that it must not accept elsewhere).
import { env } from "cloudflare:workers";
import { describe, expect, it } from "vitest";
import { sha256Hex } from "../../src/lib/crypto.ts";
import { PEER_JOIN_SQL } from "../../src/modules/peers/upgrade.ts";
import { SELF } from "cloudflare:test";
import { FrameType } from "@monoptah/protocol";
import { authedCall, loginAs } from "../support/accounts.ts";
import { call } from "../helpers.ts";
import { json } from "./support/api-support.ts";
import { addDesktop, addToken, closeAll, connect, connectDesktop, desktopHeaders, desktopPath, devicePath, deviceHeaders, hs1, type Sock } from "./support/relay-support.ts";
import { addPeerRow, addPeerToken, connectPeer, peerHeaders, peerPath, seedPeerRoom } from "./support/peer-support.ts";
import { createTestUser } from "../support/accounts.ts";

async function lookup(token: string, executorId: string) {
  return env.DB.prepare(PEER_JOIN_SQL).bind(await sha256Hex(token), executorId).first<{ peer_id: string; state: string }>();
}

describe("the peer join lookup (PEER_JOIN_SQL)", () => {
  it("accepts a pending and a confirmed peer of the executor", async () => {
    const confirmed = await seedPeerRoom({ state: "confirmed" });
    const pending = await seedPeerRoom({ state: "pending" });
    expect(await lookup(confirmed.peerToken, confirmed.desktopId)).toMatchObject({ peer_id: confirmed.peerId, state: "confirmed" });
    expect(await lookup(pending.peerToken, pending.desktopId)).toMatchObject({ peer_id: pending.peerId, state: "pending" });
  });

  it("refuses a token for another executor", async () => {
    const f = await seedPeerRoom();
    const other = await addDesktop(f.userId);
    expect(await lookup(f.peerToken, other)).toBeNull();
    expect(await lookup(f.peerToken, f.primaryId)).toBeNull();
  });

  it("refuses an unknown token and a revoked token", async () => {
    const f = await seedPeerRoom();
    expect(await lookup("peer-not-a-token", f.desktopId)).toBeNull();
    const revoked = await addPeerToken(f.peerId, { revoked: true });
    expect(await lookup(revoked, f.desktopId)).toBeNull();
    // The other token of the same peer still works.
    expect(await lookup(f.peerToken, f.desktopId)).not.toBeNull();
  });

  it("refuses a revoked peer row", async () => {
    const f = await seedPeerRoom();
    await env.DB.prepare("UPDATE desktop_peers SET state = 'revoked', revoked_at = 2 WHERE id = ?").bind(f.peerId).run();
    expect(await lookup(f.peerToken, f.desktopId)).toBeNull();
  });

  it("refuses a revoked executor or primary desktop", async () => {
    const f = await seedPeerRoom();
    await env.DB.prepare("UPDATE desktops SET revoked_at = 2 WHERE id = ?").bind(f.primaryId).run();
    expect(await lookup(f.peerToken, f.desktopId)).toBeNull();
    await env.DB.prepare("UPDATE desktops SET revoked_at = NULL WHERE id = ?").bind(f.primaryId).run();
    expect(await lookup(f.peerToken, f.desktopId)).not.toBeNull();
    await env.DB.prepare("UPDATE desktops SET revoked_at = 2 WHERE id = ?").bind(f.desktopId).run();
    expect(await lookup(f.peerToken, f.desktopId)).toBeNull();
  });

  it("refuses a link whose desktops belong to another user than the link", async () => {
    const f = await seedPeerRoom();
    const stranger = await createTestUser(env);
    await env.DB.prepare("UPDATE desktop_peers SET user_id = ? WHERE id = ?").bind(stranger.id, f.peerId).run();
    expect(await lookup(f.peerToken, f.desktopId)).toBeNull();
    // A primary that belongs to another user, with a link row claiming the executor's user, is refused too.
    const g = await seedPeerRoom();
    const foreign = await addDesktop(stranger.id);
    const peerId = await addPeerRow(g.userId, foreign, g.desktopId);
    expect(await lookup(await addPeerToken(peerId), g.desktopId)).toBeNull();
  });

  it("refuses a blocked owner", async () => {
    const f = await seedPeerRoom();
    await env.DB.prepare("UPDATE users SET status = 'blocked' WHERE id = ?").bind(f.userId).run();
    expect(await lookup(f.peerToken, f.desktopId)).toBeNull();
  });

  it("has no full table scan", async () => {
    const { results } = await env.DB.prepare(`EXPLAIN QUERY PLAN ${PEER_JOIN_SQL}`).bind("h", "e").all<{ detail: string }>();
    expect(results.length).toBeGreaterThan(0);
    for (const row of results) expect(row.detail, row.detail).not.toMatch(/^SCAN /);
  });
});

describe("GET /relay/peer/:executorId", () => {
  it("answers 426 without an upgrade", async () => {
    const f = await seedPeerRoom();
    const res = await fetch_(peerPath(f.desktopId), peerHeaders(f.peerToken), false);
    expect(res.status).toBe(426);
  });

  it("accepts a peer token of this executor and a pending peer too, and tells the peer the desktop is offline", async () => {
    const f = await seedPeerRoom({ state: "pending" });
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await peer.until(() => peer.ctrl().length === 1);
    expect(peer.ctrl()[0]).toMatchObject({ t: "presence", desktop: "offline" });
    expect(peer.closeCode).toBeNull();
    await closeAll(peer);
  });

  it("closes a missing token with 4001 and an unknown token with 4003", async () => {
    const f = await seedPeerRoom();
    expect(await (await connect(peerPath(f.desktopId), {})).closed()).toBe(4001);
    expect(await (await connectPeer(f.desktopId, "peer-unknown")).closed()).toBe(4003);
  });

  it("refuses the ordinary relay token of the desktop, whatever its scopes", async () => {
    const f = await seedPeerRoom();
    expect(await (await connectPeer(f.desktopId, f.token)).closed()).toBe(4003);
    expect(await (await connectPeer(f.primaryId, await addToken(f.primaryId))).closed()).toBe(4003);
  });

  it("refuses a peer token on /relay/desktop/:id", async () => {
    const f = await seedPeerRoom();
    const refused = await connect(desktopPath(f.desktopId), desktopHeaders(f.peerToken));
    expect(await refused.closed()).toBe(4001);
    // And the room has no desktop socket from it.
    const device: Sock = await connect(peerPath(f.desktopId), peerHeaders(f.peerToken));
    await device.until(() => device.ctrl().length === 1);
    expect(device.ctrl()[0]).toMatchObject({ desktop: "offline" });
    await closeAll(device);
  });

  it("refuses a peer token of another executor", async () => {
    const f = await seedPeerRoom();
    const other = await seedPeerRoom();
    expect(await (await connectPeer(other.desktopId, f.peerToken)).closed()).toBe(4003);
  });

  it("strips a client supplied x-peer: a browser that sends it is still a browser (no channel enforcement)", async () => {
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const browser = await connect(devicePath(f.desktopId, f.deviceId), { ...deviceHeaders(f.session), "x-peer": "1" });
    await browser.until(() => browser.ctrl().length === 1);
    // A peer socket would be closed for channel 1 (below 0x8000); a browser is not.
    browser.send(hs1(f.deviceId, 1));
    await desktop.until(() => desktop.ofType(FrameType.HS1).length === 1);
    expect(browser.closeCode).toBeNull();
    await closeAll(desktop, browser);
  });

  describe("after the link ends", () => {
    it("refuses a new join and closes the live socket (4003) after a peer revoke", async () => {
      const f = await seedPeerRoom();
      const peer = await connectPeer(f.desktopId, f.peerToken);
      await peer.until(() => peer.ctrl().length === 1);
      const fresh = await loginAs(f.userId, { fresh: true });
      const res = await authedCall(fresh, `/api/desktops/${f.desktopId}/peers/${f.peerId}`, json({ state: "revoked" }, "PUT"));
      expect(res.status).toBe(200);
      expect(await peer.closed(1000)).toBe(4003);
      expect(await (await connectPeer(f.desktopId, f.peerToken)).closed()).toBe(4003);
    });

    it("refuses a new join and closes the live socket after the primary unpairs", async () => {
      const f = await seedPeerRoom();
      const primaryToken = await addToken(f.primaryId);
      const peer = await connectPeer(f.desktopId, f.peerToken);
      await peer.until(() => peer.ctrl().length === 1);
      const res = await call("/api/desktop/me", { method: "DELETE", headers: { Authorization: `Bearer ${primaryToken}` } });
      expect(res.status).toBe(200);
      expect(await peer.closed(1000)).toBe(4003);
      expect(await (await connectPeer(f.desktopId, f.peerToken)).closed()).toBe(4003);
      // The row is back to pending and its token is revoked, so only a new claim can open the link again.
      expect(await env.DB.prepare("SELECT state FROM desktop_peers WHERE id = ?").bind(f.peerId).first()).toEqual({ state: "pending" });
      expect((await env.DB.prepare("SELECT revoked_at FROM peer_tokens WHERE peer_id = ?").bind(f.peerId).first<{ revoked_at: number | null }>())?.revoked_at).not.toBeNull();
    });

    it("refuses a new join and closes the live socket after the primary desktop is deleted", async () => {
      const f = await seedPeerRoom();
      const peer = await connectPeer(f.desktopId, f.peerToken);
      await peer.until(() => peer.ctrl().length === 1);
      const fresh = await loginAs(f.userId, { fresh: true });
      expect((await authedCall(fresh, `/api/desktops/${f.primaryId}`, { method: "DELETE" })).status).toBe(200);
      expect(await peer.closed(1000)).toBe(4003);
      expect(await (await connectPeer(f.desktopId, f.peerToken)).closed()).toBe(4003);
    });

    it("refuses a new join after the executor desktop is deleted", async () => {
      const f = await seedPeerRoom();
      const fresh = await loginAs(f.userId, { fresh: true });
      expect((await authedCall(fresh, `/api/desktops/${f.desktopId}`, { method: "DELETE" })).status).toBe(200);
      expect(await (await connectPeer(f.desktopId, f.peerToken)).closed()).toBe(4003);
    });
  });
});

/** A request through the Worker without the WebSocket upgrade header when `upgrade` is false. */
async function fetch_(path: string, headers: Record<string, string>, upgrade: boolean): Promise<Response> {
  return SELF.fetch(`${env.RP_ORIGIN}${path}`, { headers: { ...(upgrade ? { Upgrade: "websocket" } : {}), ...headers } });
}
