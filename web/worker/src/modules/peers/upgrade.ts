// `GET /relay/peer/:executorId`: the upgrade of a primary desktop that dials an executor's room. It authenticates with
// a peer token (its own table, no scope), never with a desktop token or a cookie. The room gets the same internal headers
// as a browser device plus `x-peer: 1`, and `x-device-id` is the peer id, so the executor's session table and the room's
// `device:<peerId>` tag treat the socket like a device socket while the room enforces the peer channel range on it.
import type { Handler } from "hono";
import { CloseCodes } from "@monoptah/protocol";
import { apiError, type AppEnv } from "../../http.ts";
import { sha256Hex } from "../../lib/crypto.ts";
import { nowSeconds } from "../../lib/time.ts";
import { forward, isUpgrade, refuse } from "../relay/index.ts";
import { TOKEN_TOUCH_INTERVAL_SECONDS, bearerToken, consumeTokenLimit } from "../desktops/token.ts";

/**
 * One indexed lookup (unique index `peer_tokens_token_hash_unique`, then primary keys): the token is not revoked, its
 * peer link is for exactly this executor and is not `revoked` (`pending` may join and handshake, nothing more), both
 * desktops belong to the link's user and are live, and the owner is active. Binds: token hash, executor desktop id.
 */
export const PEER_JOIN_SQL =
  "SELECT t.id AS token_id, t.last_used_at AS last_used_at, p.id AS peer_id, p.state AS state, p.user_id AS user_id FROM peer_tokens t JOIN desktop_peers p ON p.id = t.peer_id JOIN desktops pd ON pd.id = p.primary_desktop_id JOIN desktops ed ON ed.id = p.executor_desktop_id JOIN users u ON u.id = p.user_id WHERE t.token_hash = ? AND t.revoked_at IS NULL AND p.executor_desktop_id = ? AND p.state != 'revoked' AND pd.user_id = p.user_id AND ed.user_id = p.user_id AND pd.revoked_at IS NULL AND ed.revoked_at IS NULL AND u.status = 'active'";
/** Conditional on the old `last_used_at`, so concurrent upgrades write once per interval. */
export const PEER_TOKEN_TOUCH_SQL = "UPDATE peer_tokens SET last_used_at = ? WHERE id = ? AND (last_used_at IS NULL OR last_used_at <= ?)";

interface JoinRow {
  token_id: string;
  last_used_at: number | null;
  peer_id: string;
  state: "pending" | "confirmed";
  user_id: string;
}

export const peerUpgrade: Handler<AppEnv> = async (c) => {
  if (!isUpgrade(c)) return apiError(c, 426, "invalid", "WebSocket upgrade required");
  const executorId = c.req.param("executorId") ?? "";
  const limited = await consumeTokenLimit(c.req.raw, "relay");
  if (limited && !limited.result.ok) return refuse(CloseCodes.RATE_LIMITED);
  const token = bearerToken(c.req.raw);
  if (token === null) return refuse(CloseCodes.UNAUTHORIZED);
  const hash = limited?.hash ?? (await sha256Hex(token));
  // Like the device join: one lookup that does not say which check failed, so every failure is 4003.
  const row = await c.env.DB.prepare(PEER_JOIN_SQL).bind(hash, executorId).first<JoinRow>();
  if (!row) return refuse(CloseCodes.REVOKED);
  const now = nowSeconds();
  if (row.last_used_at === null || now - row.last_used_at >= TOKEN_TOUCH_INTERVAL_SECONDS) {
    await c.env.DB.prepare(PEER_TOKEN_TOUCH_SQL).bind(now, row.token_id, now - TOKEN_TOUCH_INTERVAL_SECONDS).run();
  }
  return forward(c, executorId, { "x-role": "device", "x-peer": "1", "x-device-id": row.peer_id, "x-user-id": row.user_id, "x-grant-state": row.state });
};
