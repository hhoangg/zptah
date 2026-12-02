// Peer sockets in the DesktopRoom (multi-desktop Chief): a peer keeps role "device" (no third role), gets `peer: true`
// from the Worker's internal header, uses the same `device:<peerId>` tag as a browser, is counted apart from browsers,
// and is closed (4012) for a channel below the peer range. A browser socket is never closed for its channel.
import { env } from "cloudflare:workers";
import { runInDurableObject } from "cloudflare:test";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FrameType, PEER_CHANNEL_MIN, ROOM_QUOTAS } from "@monoptah/protocol";
import { PENDING_DEVICE_SOCKETS_PER_ROOM } from "../../src/relay/DesktopRoom.ts";
import { binary, closeAll, connectDesktop, connectDevice, hs1, roomStub, seedExtraDevice, type Sock } from "./support/relay-support.ts";
import { addSecondPeer, connectPeer, PEER_CHANNEL, seedPeerRoom } from "./support/peer-support.ts";

afterEach(() => vi.restoreAllMocks());

const IN_RANGE = "relay browser_in_peer_range";

function spyLog(): string[] {
  const lines: string[] = [];
  vi.spyOn(console, "log").mockImplementation((...args: unknown[]) => void lines.push(args.map(String).join(" ")));
  return lines;
}

describe("a peer socket", () => {
  it("receives HS2 and TRANSPORT from the desktop through the device tag, and its frames reach the desktop with the peer id", async () => {
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await peer.until(() => peer.ctrl().length === 1);
    // The desktop learns of the peer through a peer event.
    await desktop.until(() => desktop.ctrl().some((c) => (c as { t?: string; event?: string; id?: string }).t === "peer" && (c as { event?: string }).event === "joined" && (c as { id?: string }).id === f.peerId));

    peer.send(hs1(f.peerId, PEER_CHANNEL, 8));
    await desktop.until(() => desktop.ofType(FrameType.HS1).length === 1);
    expect(desktop.ofType(FrameType.HS1)[0]).toMatchObject({ deviceId: f.peerId, channel: PEER_CHANNEL });

    desktop.sendFrame(FrameType.HS2, f.peerId, PEER_CHANNEL, binary(4, 9));
    desktop.sendFrame(FrameType.TRANSPORT, f.peerId, PEER_CHANNEL, binary(4, 5));
    await peer.until(() => peer.ofType(FrameType.HS2).length === 1 && peer.ofType(FrameType.TRANSPORT).length === 1);
    await closeAll(desktop, peer);
  });

  it("has the device role and peer: true, no expiresAt even when an expiry header is passed straight to the room", async () => {
    const f = await seedPeerRoom();
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await peer.until(() => peer.ctrl().length === 1);
    const past = String(Math.floor(Date.now() / 1000) - 3600);
    // Straight to the room: the Worker never sends an expiry for a peer, and the room ignores one if it were sent.
    const direct = await roomStub(f.desktopId).fetch(
      new Request("http://room/", { headers: { Upgrade: "websocket", "x-role": "device", "x-peer": "1", "x-desktop-id": f.desktopId, "x-device-id": crypto.randomUUID(), "x-user-id": f.userId, "x-session-expires-at": past } }),
    );
    expect(direct.status).toBe(101);
    const attachments = await runInDurableObject(roomStub(f.desktopId), (_instance, state) =>
      state.getWebSockets().map((ws) => ws.deserializeAttachment() as { role: string; peer?: boolean; expiresAt?: number; sessionIdHash: string | null; deviceId: string }),
    );
    expect(attachments.length).toBeGreaterThanOrEqual(2);
    for (const att of attachments) {
      expect(att.role).toBe("device");
      expect(att.peer).toBe(true);
      expect(att.expiresAt).toBeUndefined();
      expect(att.sessionIdHash).toBeNull();
    }
    expect(attachments.some((att) => att.deviceId === f.peerId)).toBe(true);
    direct.webSocket?.accept();
    direct.webSocket?.close(1000);
    await closeAll(peer);
  });

  it("does not use a third role: a browser socket has no peer flag", async () => {
    const f = await seedPeerRoom();
    const browser = await connectDevice(f, f.deviceId);
    await browser.until(() => browser.ctrl().length === 1);
    const attachments = await runInDurableObject(roomStub(f.desktopId), (_instance, state) => state.getWebSockets().map((ws) => ws.deserializeAttachment() as { role: string; peer?: boolean; expiresAt?: number }));
    expect(attachments).toHaveLength(1);
    expect(attachments[0]?.role).toBe("device");
    expect(attachments[0]?.peer).toBeUndefined();
    expect(attachments[0]?.expiresAt).toBeGreaterThan(0);
    await closeAll(browser);
  });

  it("overwrites a device id the peer claims", async () => {
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await peer.until(() => peer.ctrl().length === 1);
    peer.send(hs1(f.deviceId, PEER_CHANNEL));
    await desktop.until(() => desktop.ofType(FrameType.HS1).length === 1);
    expect(desktop.ofType(FrameType.HS1)[0]?.deviceId).toBe(f.peerId);
    await closeAll(desktop, peer);
  });

  it("forwards only HS1, TRANSPORT and BYE: HS2, CTRL and ERROR from a peer are dropped", async () => {
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await peer.until(() => peer.ctrl().length === 1);
    peer.sendFrame(FrameType.HS2, f.peerId, PEER_CHANNEL);
    peer.sendFrame(FrameType.CTRL, f.peerId, PEER_CHANNEL, new TextEncoder().encode('{"t":"grants"}'));
    peer.sendFrame(FrameType.ERROR, f.peerId, PEER_CHANNEL);
    peer.sendFrame(FrameType.HS1, f.peerId, PEER_CHANNEL, binary(2, 1));
    peer.sendFrame(FrameType.TRANSPORT, f.peerId, PEER_CHANNEL, binary(2, 2));
    peer.sendFrame(FrameType.BYE, f.peerId, PEER_CHANNEL);
    await desktop.until(() => desktop.ofType(FrameType.BYE).length === 1);
    expect(desktop.ofType(FrameType.HS2)).toHaveLength(0);
    expect(desktop.ofType(FrameType.ERROR)).toHaveLength(0);
    expect(desktop.ofType(FrameType.HS1)).toHaveLength(1);
    expect(desktop.ofType(FrameType.TRANSPORT)).toHaveLength(1);
    expect(peer.closeCode).toBeNull();
    await closeAll(desktop, peer);
  });

  it("closes a peer with 4012 for a frame below the peer channel range, on any frame type", async () => {
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    for (const channel of [0, 1, PEER_CHANNEL_MIN - 1]) {
      const peer = await connectPeer(f.desktopId, f.peerToken);
      await peer.until(() => peer.ctrl().length === 1);
      peer.send(hs1(f.peerId, channel));
      expect(await peer.closed(1000), `channel ${channel}`).toBe(4012);
    }
    const another = await addSecondPeer(f);
    const wrongType = await connectPeer(f.desktopId, another.peerToken);
    await wrongType.until(() => wrongType.ctrl().length === 1);
    wrongType.sendFrame(FrameType.HS2, another.peerId, 5);
    expect(await wrongType.closed(1000)).toBe(4012);
    expect(desktop.ofType(FrameType.HS1)).toHaveLength(0);
    await closeAll(desktop);
  });

  it("accepts the first channel of the peer range and the last one", async () => {
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await peer.until(() => peer.ctrl().length === 1);
    peer.send(hs1(f.peerId, PEER_CHANNEL_MIN));
    peer.send(hs1(f.peerId, 0xffff));
    await desktop.until(() => desktop.ofType(FrameType.HS1).length === 2);
    expect(peer.closeCode).toBeNull();
    await closeAll(desktop, peer);
  });

  it("sends BYE to the desktop for each channel it used when it is revoked, and the desktop sees it leave", async () => {
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await peer.until(() => peer.ctrl().length === 1);
    peer.send(hs1(f.peerId, PEER_CHANNEL));
    await desktop.until(() => desktop.ofType(FrameType.HS1).length === 1);
    await roomStub(f.desktopId).revoke({ deviceId: f.peerId }, 4003);
    expect(await peer.closed(1000)).toBe(4003);
    await desktop.until(() => desktop.ofType(FrameType.BYE).length === 1);
    expect(desktop.ofType(FrameType.BYE)[0]).toMatchObject({ deviceId: f.peerId, channel: PEER_CHANNEL });
    await desktop.until(() => desktop.ctrl().some((c) => (c as { event?: string }).event === "left"));
    await closeAll(desktop);
  });
});

describe("peer CTRL events to the desktop", () => {
  type Ev = { t?: string; id?: string; event?: string };
  const events = (desktop: Sock): Ev[] => desktop.ctrl().map((c) => c as Ev);

  it("sends peer joined on connect and peer left on close, never a device event for a peer", async () => {
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await desktop.until(() => events(desktop).some((e) => e.t === "peer" && e.id === f.peerId && e.event === "joined"));
    peer.ws.close(1000);
    await desktop.until(() => events(desktop).some((e) => e.t === "peer" && e.id === f.peerId && e.event === "left"));
    expect(events(desktop).filter((e) => e.t === "device")).toEqual([]);
    await closeAll(desktop);
  });

  it("replays a peer already in the room when the desktop socket attaches", async () => {
    const f = await seedPeerRoom();
    const first = await connectDesktop(f);
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await first.until(() => events(first).some((e) => e.t === "peer" && e.event === "joined"));
    const second = await connectDesktop(f);
    await second.until(() => events(second).some((e) => e.t === "peer" && e.id === f.peerId && e.event === "joined"));
    peer.ws.close(1000);
    await closeAll(first);
    await closeAll(second);
  });

  it("sends peer left when the peer is revoked", async () => {
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await desktop.until(() => events(desktop).some((e) => e.t === "peer" && e.event === "joined"));
    await roomStub(f.desktopId).revoke({ deviceId: f.peerId }, 4003);
    expect(await peer.closed(1000)).toBe(4003);
    await desktop.until(() => events(desktop).some((e) => e.t === "peer" && e.id === f.peerId && e.event === "left"));
    expect(events(desktop).filter((e) => e.t === "device")).toEqual([]);
    await closeAll(desktop);
  });

  it("still sends the device event for a browser and no peer event", async () => {
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const browser = await connectDevice(f, f.deviceId);
    await desktop.until(() => events(desktop).some((e) => e.t === "device" && e.id === f.deviceId && e.event === "joined"));
    browser.ws.close(1000);
    await desktop.until(() => events(desktop).some((e) => e.t === "device" && e.id === f.deviceId && e.event === "left"));
    expect(events(desktop).filter((e) => e.t === "peer")).toEqual([]);
    await closeAll(desktop);
  });
});

describe("revoke of a peer id", () => {
  it("closes only the peer with 4003, remembers it in storage and refuses a join that races it", async () => {
    const f = await seedPeerRoom();
    const second = await addSecondPeer(f);
    const peer = await connectPeer(f.desktopId, f.peerToken);
    const keep = await connectPeer(f.desktopId, second.peerToken);
    const browser = await connectDevice(f, f.deviceId);
    await keep.until(() => keep.ctrl().length === 1);
    await roomStub(f.desktopId).revoke({ deviceId: f.peerId }, 4003);
    expect(await peer.closed(1000)).toBe(4003);
    expect(keep.closeCode).toBeNull();
    expect(browser.closeCode).toBeNull();
    // The memory is in the room's storage, so it survives eviction; D1 still allows the join here (the race).
    const stored = await runInDurableObject(roomStub(f.desktopId), (_instance, state) => state.storage.get<{ devices: Record<string, number> }>("revoked"));
    expect(Object.keys(stored?.devices ?? {})).toContain(f.peerId);
    expect(await (await connectPeer(f.desktopId, f.peerToken)).closed(1000)).toBe(4003);
    await closeAll(keep, browser);
  });
});

describe("peer quotas, apart from browsers", () => {
  it("fits 16 browsers and 2 peers in one room, and a 3rd peer closes 4010", async () => {
    const f = await seedPeerRoom();
    const second = await addSecondPeer(f);
    const third = await addSecondPeer(f);
    const browsers: Sock[] = [];
    for (let d = 0; d < 4; d++) {
      const id = d === 0 ? f.deviceId : await seedExtraDevice(f);
      for (let i = 0; i < 4; i++) browsers.push(await connectDevice(f, id));
    }
    expect(browsers).toHaveLength(ROOM_QUOTAS.deviceSocketsPerRoom);
    const a = await connectPeer(f.desktopId, f.peerToken);
    const b = await connectPeer(f.desktopId, second.peerToken);
    await a.until(() => a.ctrl().length === 1);
    await b.until(() => b.ctrl().length === 1);
    const c = await connectPeer(f.desktopId, third.peerToken);
    expect(await c.closed(1000)).toBe(4010);
    expect(a.closeCode).toBeNull();
    expect(b.closeCode).toBeNull();
    expect(browsers.every((s) => s.closeCode === null)).toBe(true);
    // A 17th browser still closes 4010: peers do not make room for browsers either.
    const extra = await connectDevice(f, await seedExtraDevice(f));
    expect(await extra.closed(1000)).toBe(4010);
    await closeAll(a, b, ...browsers);
  });

  it("does not count a full set of browsers against the peers", async () => {
    const f = await seedPeerRoom();
    const browsers: Sock[] = [];
    for (let d = 0; d < 4; d++) {
      const id = d === 0 ? f.deviceId : await seedExtraDevice(f);
      for (let i = 0; i < 4; i++) browsers.push(await connectDevice(f, id));
    }
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await peer.until(() => peer.ctrl().length === 1);
    expect(peer.closeCode).toBeNull();
    await closeAll(peer, ...browsers);
  });

  it("replaces the stale socket of a peer id that dials again: the old one closes 4009, the new one is accepted", async () => {
    const f = await seedPeerRoom();
    const first = await connectPeer(f.desktopId, f.peerToken);
    await first.until(() => first.ctrl().length === 1);
    const again = await connectPeer(f.desktopId, f.peerToken);
    expect(await first.closed(1000)).toBe(4009);
    await again.until(() => again.ctrl().length === 1);
    expect(again.closeCode).toBeNull();
    await closeAll(again);
  });

  it("does not take a re-dial of a peer id for a third peer: the room holds 2 different peers and the re-dial still joins", async () => {
    const f = await seedPeerRoom();
    const second = await addSecondPeer(f);
    const a = await connectPeer(f.desktopId, f.peerToken);
    const b = await connectPeer(f.desktopId, second.peerToken);
    await a.until(() => a.ctrl().length === 1);
    await b.until(() => b.ctrl().length === 1);
    const redial = await connectPeer(f.desktopId, f.peerToken);
    expect(await a.closed(1000)).toBe(4009);
    await redial.until(() => redial.ctrl().length === 1);
    expect(redial.closeCode).toBeNull();
    expect(b.closeCode).toBeNull();
    // Still two different peers at most: a third distinct peer closes 4010.
    const third = await addSecondPeer(f);
    expect(await (await connectPeer(f.desktopId, third.peerToken)).closed(1000)).toBe(4010);
    await closeAll(redial, b);
  });

  it("does not count pending peers against the pending-device cap of the browsers", async () => {
    const f = await seedPeerRoom({ state: "pending" });
    await env.DB.prepare("UPDATE device_grants SET state = 'pending' WHERE device_id = ?").bind(f.deviceId).run();
    const pendingBrowsers: Sock[] = [];
    for (let i = 0; i < PENDING_DEVICE_SOCKETS_PER_ROOM; i++) pendingBrowsers.push(await connectDevice(f, f.deviceId));
    // The pending cap of the browsers is full, and a pending peer still joins: peers are counted apart.
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await peer.until(() => peer.ctrl().length === 1);
    expect(peer.closeCode).toBeNull();
    // And the other way round: the pending peer took no pending slot, which is full for browsers only.
    const other = await seedExtraDevice(f);
    await env.DB.prepare("UPDATE device_grants SET state = 'pending' WHERE device_id = ?").bind(other).run();
    expect(await (await connectDevice(f, other)).closed(1000)).toBe(4010);
    await closeAll(peer, ...pendingBrowsers);
  });
});

describe("a browser socket and the peer channel range", () => {
  it("is never closed for its channel: the frame is forwarded and the metric is counted", async () => {
    const lines = spyLog();
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const browser = await connectDevice(f, f.deviceId);
    await browser.until(() => browser.ctrl().length === 1);
    browser.send(hs1(f.deviceId, PEER_CHANNEL));
    browser.send(hs1(f.deviceId, 0xffff));
    await desktop.until(() => desktop.ofType(FrameType.HS1).length === 2);
    expect(browser.closeCode).toBeNull();
    expect(lines.filter((line) => line === IN_RANGE)).toHaveLength(2);
    // The browser can keep going on a channel below the range, and on the same channel again without a second count.
    browser.send(hs1(f.deviceId, 3));
    browser.send(hs1(f.deviceId, PEER_CHANNEL));
    await desktop.until(() => desktop.ofType(FrameType.HS1).length === 4);
    expect(browser.closeCode).toBeNull();
    expect(lines.filter((line) => line === IN_RANGE)).toHaveLength(2);
    await closeAll(desktop, browser);
  });

  it("logs once per socket and channel even after the browser used 32 channels", async () => {
    const lines = spyLog();
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const browser = await connectDevice(f, f.deviceId);
    await browser.until(() => browser.ctrl().length === 1);
    // 32 channels below the range fill the per-socket channel record.
    for (let channel = 1; channel <= 32; channel++) browser.send(hs1(f.deviceId, channel));
    await desktop.until(() => desktop.ofType(FrameType.HS1).length === 32);
    expect(lines.filter((line) => line === IN_RANGE)).toHaveLength(0);
    for (const channel of [PEER_CHANNEL, PEER_CHANNEL, 0xffff, 0xffff, PEER_CHANNEL]) browser.send(hs1(f.deviceId, channel));
    await desktop.until(() => desktop.ofType(FrameType.HS1).length === 37);
    expect(browser.closeCode).toBeNull();
    expect(lines.filter((line) => line === IN_RANGE)).toHaveLength(2);
    await closeAll(desktop, browser);
  });

  it("does not count a browser below the range, nor a peer", async () => {
    const lines = spyLog();
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const browser = await connectDevice(f, f.deviceId);
    const peer = await connectPeer(f.desktopId, f.peerToken);
    await browser.until(() => browser.ctrl().length === 1);
    browser.send(hs1(f.deviceId, 0x7fff));
    peer.send(hs1(f.peerId, PEER_CHANNEL));
    await desktop.until(() => desktop.ofType(FrameType.HS1).length === 2);
    expect(lines.filter((line) => line === IN_RANGE)).toHaveLength(0);
    await closeAll(desktop, browser, peer);
  });

  it("logs only metadata: the line carries no frame bytes", async () => {
    const lines = spyLog();
    const f = await seedPeerRoom();
    const desktop = await connectDesktop(f);
    const browser = await connectDevice(f, f.deviceId);
    await browser.until(() => browser.ctrl().length === 1);
    const marker = "SECRETPEERMARKER";
    browser.sendFrame(FrameType.TRANSPORT, f.deviceId, PEER_CHANNEL, new TextEncoder().encode(marker));
    await desktop.until(() => desktop.ofType(FrameType.TRANSPORT).length === 1);
    expect(lines.join("\n")).not.toContain(marker);
    await closeAll(desktop, browser);
  });
});
