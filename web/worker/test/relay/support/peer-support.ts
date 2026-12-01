// Fixtures for the peer tests (multi-desktop Chief). Rows are written straight into D1, like relay-support.ts.
import { env } from "cloudflare:workers";
import { sha256Hex } from "../../../src/lib/crypto.ts";
import { addDesktop, connect, seedRoom, type RoomFixture, type Sock } from "./relay-support.ts";

export const PEER_CHANNEL = 0x8001;

export interface PeerFixture extends RoomFixture {
  /** A second desktop of the same user: the primary. `desktopId` of the room fixture is the executor. */
  primaryId: string;
  peerId: string;
  peerToken: string;
}

export async function addPeerRow(
  userId: string,
  primaryId: string,
  executorId: string,
  options: { state?: "pending" | "confirmed" | "revoked"; permission?: "read" | "control" | null } = {},
): Promise<string> {
  const id = crypto.randomUUID();
  const state = options.state ?? "confirmed";
  await env.DB.prepare(
    "INSERT INTO desktop_peers (id, user_id, primary_desktop_id, executor_desktop_id, state, permission, confirmed_at, created_at, updated_at, revoked_at) VALUES (?, ?, ?, ?, ?, ?, ?, 1, 1, ?)",
  )
    .bind(id, userId, primaryId, executorId, state, options.permission ?? (state === "confirmed" ? "read" : null), state === "confirmed" ? 1 : null, state === "revoked" ? 2 : null)
    .run();
  return id;
}

export async function addPeerToken(peerId: string, options: { revoked?: boolean } = {}): Promise<string> {
  const token = `peer-${crypto.randomUUID()}`;
  await env.DB.prepare("INSERT INTO peer_tokens (id, peer_id, token_hash, created_at, revoked_at) VALUES (?, ?, ?, 1, ?)")
    .bind(crypto.randomUUID(), peerId, await sha256Hex(token), options.revoked ? 2 : null)
    .run();
  return token;
}

/** A room fixture (user, executor desktop, device) plus a primary desktop of the same user linked as a confirmed peer with a token. */
export async function seedPeerRoom(options: { state?: "pending" | "confirmed" } = {}): Promise<PeerFixture> {
  const f = await seedRoom();
  const primaryId = await addDesktop(f.userId);
  const peerId = await addPeerRow(f.userId, primaryId, f.desktopId, { state: options.state ?? "confirmed" });
  return { ...f, primaryId, peerId, peerToken: await addPeerToken(peerId) };
}

/** Another primary linked to the same executor, with its own peer id and token. */
export async function addSecondPeer(f: PeerFixture): Promise<{ peerId: string; peerToken: string }> {
  const primaryId = await addDesktop(f.userId);
  const peerId = await addPeerRow(f.userId, primaryId, f.desktopId);
  return { peerId, peerToken: await addPeerToken(peerId) };
}

export const peerPath = (executorId: string): string => `/relay/peer/${executorId}`;
export const peerHeaders = (token: string): Record<string, string> => ({ Authorization: `Bearer ${token}` });
export const connectPeer = (executorId: string, token: string): Promise<Sock> => connect(peerPath(executorId), peerHeaders(token));
