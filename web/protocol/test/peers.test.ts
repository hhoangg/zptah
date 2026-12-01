import { describe, expect, it } from "vitest";
import {
  API_ROUTES,
  BROWSER_CHANNEL_MAX,
  ChiefProposalSchema,
  ChiefRouteSchema,
  ClaimPeerBody,
  DesktopPeerStateBody,
  LinkPeerBody,
  LinkPeerResponse,
  MovePeerBody,
  PEER_CHANNEL_MIN,
  PeerSchema,
  PutPeerBody,
  ROOM_QUOTAS,
  routesOfModule,
} from "../src/index.ts";

const PEER = {
  peerId: "p1",
  role: "executor",
  primaryDesktopId: "d1",
  primaryName: "Laptop",
  primaryFingerprint: "ab".repeat(32),
  executorDesktopId: "d2",
  executorName: "Workstation",
  state: "pending",
  permission: null,
  requestedPermission: null,
  claimable: true,
  confirmedAt: null,
  createdAt: 1,
  updatedAt: 1,
} as const;

describe("peer channel range and room quotas", () => {
  it("reserves 0x8000 and above for peer sockets", () => {
    expect(PEER_CHANNEL_MIN).toBe(0x8000);
    expect(BROWSER_CHANNEL_MAX).toBe(0x7fff);
  });

  it("allows 2 peer sockets per room and 1 per peer, apart from the 16 device sockets", () => {
    expect(ROOM_QUOTAS.peerSocketsPerRoom).toBe(2);
    expect(ROOM_QUOTAS.peerSocketsPerPeer).toBe(1);
    expect(ROOM_QUOTAS.deviceSocketsPerRoom).toBe(16);
  });
});

describe("peer API shapes", () => {
  it("parses a peer row, the link request and the link response with its one time claim ticket", () => {
    expect(PeerSchema.parse(PEER)).toEqual(PEER);
    expect(LinkPeerBody.safeParse({ primaryDesktopId: "d1" }).success).toBe(true);
    expect(LinkPeerBody.safeParse({}).success).toBe(false);
    expect(LinkPeerResponse.safeParse({ peer: PEER, claim: { ticket: "t".repeat(43), expiresAt: 601 } }).success).toBe(true);
    expect(PeerSchema.safeParse({ ...PEER, state: "linked" }).success).toBe(false);
  });

  it("parses the move request: only the new primary, nothing carried over", () => {
    expect(MovePeerBody.safeParse({ primaryDesktopId: "d3" }).success).toBe(true);
    expect(MovePeerBody.safeParse({}).success).toBe(false);
    expect(MovePeerBody.safeParse({ primaryDesktopId: "" }).success).toBe(false);
    // A permission sent along is dropped, never passed on.
    expect(Object.keys(MovePeerBody.parse({ primaryDesktopId: "d3", permission: "control" }))).toEqual(["primaryDesktopId"]);
  });

  it("lets the web side only revoke or request a permission", () => {
    expect(PutPeerBody.safeParse({ state: "revoked" }).success).toBe(true);
    expect(PutPeerBody.safeParse({ requestedPermission: "control" }).success).toBe(true);
    expect(PutPeerBody.safeParse({ state: "confirmed" }).success).toBe(false);
    // A `permission` or `confirmed` the web side sends is dropped, never passed on.
    expect(Object.keys(PutPeerBody.parse({ permission: "control", state: "revoked" }))).toEqual(["state"]);
  });

  it("parses the claim body and the executor's state report", () => {
    expect(ClaimPeerBody.safeParse({ ticket: "abc" }).success).toBe(true);
    expect(ClaimPeerBody.safeParse({ ticket: "" }).success).toBe(false);
    expect(DesktopPeerStateBody.safeParse({ state: "confirmed", permission: "read" }).success).toBe(true);
    expect(DesktopPeerStateBody.safeParse({ state: "unknown" }).success).toBe(false);
  });

  it("registers the peers routes with the documented auth", () => {
    const byKey = Object.fromEntries(routesOfModule("peers").map((route) => [`${route.method} ${route.path}`, route.auth]));
    expect(byKey).toEqual({
      "POST /api/desktops/:id/peers": "fresh",
      "POST /api/desktops/:id/peers/:peerId/move": "fresh",
      "GET /api/desktops/:id/peers": "session",
      "PUT /api/desktops/:id/peers/:peerId": "session",
      "GET /api/desktop/peers": "token:grants",
      "POST /api/desktop/peers/:peerId/claim": "token:grants",
      "POST /api/desktop/peers/:peerId/state": "token:grants",
      "GET /relay/peer/:executorId": "token:peer",
    });
    expect(API_ROUTES.find((route) => route.path === "/relay/peer/:executorId")?.upgrade).toBe(true);
  });
});

describe("a desktopId on a Chief route", () => {
  it("stays parseable by a client that does not know it (the route schema is loose)", () => {
    const viaMono = { type: "viaMono", monoId: "m1", monoName: "Ada", desktopId: "d2" };
    const direct = { type: "direct", desktopId: "d2" };
    expect(ChiefRouteSchema.parse(viaMono)).toEqual(viaMono);
    expect(ChiefRouteSchema.parse(direct)).toEqual(direct);
    const proposal = {
      id: "p_0000abcd",
      createdAt: 1,
      route: viaMono,
      sessionTitle: "Tests",
      project: "app",
      instruction: "Run the tests",
      notes: [],
      state: "awaitingOwner",
      open: true,
      kind: "send",
      desktopId: "d2",
    };
    const parsed = ChiefProposalSchema.parse(proposal);
    expect(parsed.route).toEqual(viaMono);
    expect(parsed.desktopId).toBe("d2");
  });
});
