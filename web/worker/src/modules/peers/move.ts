// Change of primary (multi-desktop Chief, phase 4): `POST /api/desktops/:id/peers/:peerId/move`. One D1 batch revokes the
// executor's current link and creates the pending link to another primary, so there is never a moment with both or
// neither (unless the move fails, then nothing changes). Nothing is inherited: the new link has no permission and no
// requested permission, and the executor confirms it again with its own permission and selection.
import type { Handler } from "hono";
import { LinkPeerResponse, MovePeerBody } from "@monoptah/protocol";
import { apiError, respond, type AppEnv } from "../../http.ts";
import { randomToken, sha256Hex } from "../../lib/crypto.ts";
import { nowSeconds } from "../../lib/time.ts";
import { requireAuth } from "../../middleware/auth.ts";
import { notifyGrants, revokeInRooms } from "../../relay/rooms.ts";
import { auditStatement, type StatementCondition } from "../audit/audit.ts";
import {
  GET_PEER_SQL,
  INSERT_PEER_SQL,
  notFound,
  ownsDesktop,
  PAIR_PEER_SQL,
  PEER_CLAIM_TTL_SECONDS,
  REVOKE_PEER_SQL,
  REVOKE_PEER_TOKENS_SQL,
  toPeer,
  type WebRow,
} from "./handlers.ts";
import { PEER_REVOKED_CODE } from "./revoke.ts";

/** The old link is still live, belongs to the user and is the executor's. Binds: old peer id, executor id, user id. */
const OLD_LIVE = "EXISTS (SELECT 1 FROM desktop_peers WHERE id = ? AND executor_desktop_id = ? AND user_id = ? AND state != 'revoked')";
/** The new link was created by this batch. Binds: new peer id. */
const NEW_CREATED = "EXISTS (SELECT 1 FROM desktop_peers WHERE id = ?)";

/** Deletes an earlier row of the new pair, only when the move can go ahead (same guards as the insert below). */
export const MOVE_DELETE_PAIR_PEER_SQL = `DELETE FROM desktop_peers WHERE primary_desktop_id = ? AND executor_desktop_id = ? AND user_id = ?
  AND EXISTS (SELECT 1 FROM desktops WHERE id = ? AND user_id = ? AND revoked_at IS NULL)
  AND EXISTS (SELECT 1 FROM desktops WHERE id = ? AND user_id = ? AND revoked_at IS NULL)
  AND ${OLD_LIVE}`;
/** The pending link, only when both desktops are the user's and live and the old link is still live. */
export const MOVE_INSERT_PEER_SQL = `${INSERT_PEER_SQL} AND ${OLD_LIVE}`;
/** Revokes the old link only when the new one exists. Binds: now, old peer id, new peer id. */
export const MOVE_REVOKE_PEER_SQL = `${REVOKE_PEER_SQL} AND ${NEW_CREATED.replace("id = ?", "id = ?3")}`;
/** Revokes the old link's tokens only when the new one exists. Binds: now, old peer id, new peer id. */
export const MOVE_REVOKE_PEER_TOKENS_SQL = `${REVOKE_PEER_TOKENS_SQL} AND ${NEW_CREATED}`;

/**
 * `POST /api/desktops/:id/peers/:peerId/move {primaryDesktopId}` (fresh; `:id` is the executor, `:peerId` its live link).
 * Revokes that link (and its tokens and sockets, 4003) and links the other desktop as a new `pending` peer with a
 * single-use claim ticket, shown once. Audit: one `peer.move` event (it covers both the revoke and the link).
 */
export const movePeer: Handler<AppEnv> = async (c) => {
  const { user } = requireAuth(c);
  const executorId = c.req.param("id") ?? "";
  const oldId = c.req.param("peerId") ?? "";
  const body = MovePeerBody.safeParse(await c.req.json().catch(() => null));
  if (!body.success) return apiError(c, 400, "invalid", "Invalid peer move request");
  const primaryId = body.data.primaryDesktopId;
  if (primaryId === executorId) return apiError(c, 400, "invalid", "A desktop cannot be its own primary");
  if (!(await ownsDesktop(c, executorId, user.id))) return notFound(c);
  const old = await c.env.DB.prepare("SELECT primary_desktop_id, state FROM desktop_peers WHERE id = ? AND executor_desktop_id = ? AND user_id = ?")
    .bind(oldId, executorId, user.id)
    .first<{ primary_desktop_id: string; state: string }>();
  if (!old) return notFound(c, "Peer");
  if (old.state === "revoked") return apiError(c, 409, "conflict", "Peer is revoked");
  if (old.primary_desktop_id === primaryId) return apiError(c, 400, "invalid", "That desktop is already the primary of this link");
  if (!(await ownsDesktop(c, primaryId, user.id))) return notFound(c, "Primary desktop");

  const earlier = await c.env.DB.prepare(PAIR_PEER_SQL).bind(primaryId, executorId, user.id).first<{ id: string }>();
  const peerId = crypto.randomUUID();
  const ticket = randomToken(32);
  const now = nowSeconds();
  const oldLive = [oldId, executorId, user.id] as const;
  const moved: StatementCondition = {
    sql: `${NEW_CREATED} AND EXISTS (SELECT 1 FROM desktop_peers WHERE id = ? AND state = 'revoked')`,
    params: [peerId, oldId],
  };
  const results = await c.env.DB.batch([
    c.env.DB.prepare(MOVE_DELETE_PAIR_PEER_SQL).bind(primaryId, executorId, user.id, primaryId, user.id, executorId, user.id, ...oldLive),
    c.env.DB.prepare(MOVE_INSERT_PEER_SQL).bind(peerId, user.id, primaryId, executorId, now, now, await sha256Hex(ticket), now + PEER_CLAIM_TTL_SECONDS, primaryId, user.id, executorId, user.id, ...oldLive),
    c.env.DB.prepare(MOVE_REVOKE_PEER_SQL).bind(now, oldId, peerId),
    c.env.DB.prepare(MOVE_REVOKE_PEER_TOKENS_SQL).bind(now, oldId, peerId),
    auditStatement(
      c.env,
      { action: "peer.move", actorUserId: user.id, targetType: "peer", targetId: peerId, meta: { peerId, fromPeerId: oldId, primaryDesktopId: primaryId, executorDesktopId: executorId } },
      moved,
    ),
  ]);
  // A failed insert means every other statement was guarded out: the old link stays live and its sockets stay open.
  if (results[1]?.meta.changes !== 1) {
    const now2 = await c.env.DB.prepare("SELECT state FROM desktop_peers WHERE id = ?").bind(oldId).first<{ state: string }>();
    return now2?.state === "revoked" ? apiError(c, 409, "conflict", "Peer is revoked") : notFound(c);
  }
  const closed = [oldId, ...(earlier ? [earlier.id] : [])];
  await Promise.all(closed.map((deviceId) => revokeInRooms(c.env, [executorId], { deviceId }, PEER_REVOKED_CODE)));
  await Promise.all([executorId, primaryId, old.primary_desktop_id].map((desktopId) => notifyGrants(c.env, desktopId)));
  const row = await c.env.DB.prepare(GET_PEER_SQL).bind(now, user.id, executorId, peerId).first<WebRow>();
  if (!row) return notFound(c, "Peer");
  return respond(c, LinkPeerResponse, { peer: toPeer(row, executorId), claim: { ticket, expiresAt: now + PEER_CLAIM_TTL_SECONDS } }, 201);
};
