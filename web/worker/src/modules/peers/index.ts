import { defineModule, routeKey } from "../define.ts";
import { claimPeer, desktopPeerState, desktopPeers, linkPeer, listPeers, putPeer } from "./handlers.ts";
import { movePeer } from "./move.ts";
import { peerUpgrade } from "./upgrade.ts";

/** Routes of the `peers` module: a primary desktop reading an executor desktop of the same account (multi-desktop Chief). */
export const routes = defineModule("peers", {
  [routeKey({ method: "POST", path: "/api/desktops/:id/peers" })]: linkPeer,
  [routeKey({ method: "POST", path: "/api/desktops/:id/peers/:peerId/move" })]: movePeer,
  [routeKey({ method: "GET", path: "/api/desktops/:id/peers" })]: listPeers,
  [routeKey({ method: "PUT", path: "/api/desktops/:id/peers/:peerId" })]: putPeer,
  [routeKey({ method: "GET", path: "/api/desktop/peers" })]: desktopPeers,
  [routeKey({ method: "POST", path: "/api/desktop/peers/:peerId/claim" })]: claimPeer,
  [routeKey({ method: "POST", path: "/api/desktop/peers/:peerId/state" })]: desktopPeerState,
  [routeKey({ method: "GET", path: "/relay/peer/:executorId" })]: peerUpgrade,
});
