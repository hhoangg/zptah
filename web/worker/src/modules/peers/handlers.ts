// Peer routes (multi-desktop Chief): the web side and the desktop token side of the peer link state machine
// `pending -> confirmed -> revoked`. The executor desktop is the authority for `confirmed` and `permission`: only
// `POST /api/desktop/peers/:peerId/state` (the executor's token) sets them. The web side links a primary (with a fresh
// passkey), asks for a permission and revokes. A server `revoked` is final. The primary gets its peer token by
// claiming the single-use ticket the link minted.
import type { Handler } from "hono";
import {
  ClaimPeerBody,
  ClaimPeerResponse,
  DesktopPeerStateBody,
  DesktopPeersResponse,
  LinkPeerBody,
  LinkPeerResponse,
  PeerResponse,
  PeersResponse,
  PutPeerBody,
} from "@monoptah/protocol";
import { apiError, respond, type AppContext, type AppEnv } from "../../http.ts";
import { randomToken, sha256Hex } from "../../lib/crypto.ts";
import { nowSeconds } from "../../lib/time.ts";
import { requireAuth, requireFresh } from "../../middleware/auth.ts";
import { notifyGrants, revokeInRooms, revokeInRoomsChecked } from "../../relay/rooms.ts";
import { auditStatement, PREVIOUS_CHANGED, writeAudit } from "../audit/audit.ts";
import { requireDesktopToken } from "../desktops/token.ts";
import { OWN_DESKTOP_SQL } from "../grants/handlers.ts";
import { PEER_REVOKED_CODE } from "./revoke.ts";

/** A claim ticket lives 10 minutes and works once. */
export const PEER_CLAIM_TTL_SECONDS = 600;

/** The state a reader sees: a link whose desktop was revoked reads `revoked`. Binds nothing. */
const EFFECTIVE_STATE = "CASE WHEN pd.revoked_at IS NOT NULL OR ed.revoked_at IS NOT NULL THEN 'revoked' ELSE p.state END";
/** Whether an unused, unexpired claim ticket exists. `?1` is the current time. */
const CLAIMABLE = "CASE WHEN p.claim_hash IS NOT NULL AND p.claim_used_at IS NULL AND p.claim_expires_at >= ?1 AND p.state != 'revoked' THEN 1 ELSE 0 END";
const PEER_FROM = "FROM desktop_peers p JOIN desktops pd ON pd.id = p.primary_desktop_id JOIN desktops ed ON ed.id = p.executor_desktop_id";
const WEB_COLUMNS = `p.id, p.primary_desktop_id, p.executor_desktop_id, pd.name AS primary_name, ed.name AS executor_name, pd.fingerprint AS primary_fingerprint, ${EFFECTIVE_STATE} AS state, p.permission, p.requested_permission, p.confirmed_at, p.created_at, p.updated_at, ${CLAIMABLE} AS claimable`;
/** The peer links of one desktop of the user (index `desktop_peers_user_idx`). Binds: now, user id, desktop id. */
export const LIST_PEERS_SQL = `SELECT ${WEB_COLUMNS} ${PEER_FROM} WHERE p.user_id = ?2 AND (p.primary_desktop_id = ?3 OR p.executor_desktop_id = ?3) ORDER BY p.created_at, p.id`;
/** One link of one desktop of the user (primary key). Binds: now, user id, desktop id, peer id. */
export const GET_PEER_SQL = `SELECT ${WEB_COLUMNS} ${PEER_FROM} WHERE p.id = ?4 AND p.user_id = ?2 AND (p.primary_desktop_id = ?3 OR p.executor_desktop_id = ?3)`;
/** Every link this desktop is part of, with the public keys. Binds: now, desktop id. */
export const DESKTOP_PEERS_SQL = `SELECT p.id, p.primary_desktop_id, p.executor_desktop_id, pd.name AS primary_name, pd.public_key AS primary_public_key, pd.fingerprint AS primary_fingerprint, ed.name AS executor_name, ed.public_key AS executor_public_key, ed.fingerprint AS executor_fingerprint, ${EFFECTIVE_STATE} AS state, p.requested_permission, p.permission, ${CLAIMABLE} AS claimable ${PEER_FROM} WHERE p.primary_desktop_id = ?2 OR p.executor_desktop_id = ?2 ORDER BY p.created_at, p.id`;
/** The link as its executor sees it: only the executor may report on it. Binds: executor desktop id, peer id. */
export const EXECUTOR_PEER_SQL = `SELECT p.primary_desktop_id, ${EFFECTIVE_STATE} AS state, p.permission, p.requested_permission FROM desktop_peers p JOIN desktops pd ON pd.id = p.primary_desktop_id JOIN desktops ed ON ed.id = p.executor_desktop_id WHERE p.executor_desktop_id = ? AND p.id = ?`;
/** An earlier row of the same pair, replaced by a link (its id is dead: the room remembers it as revoked). */
export const PAIR_PEER_SQL = "SELECT id FROM desktop_peers WHERE primary_desktop_id = ? AND executor_desktop_id = ? AND user_id = ?";
/**
 * Deletes the one earlier row this request revoked (by id, only while it is still revoked), and only when the new link
 * can be created: the same live-desktop guard as {@link INSERT_PEER_SQL}. Deleting by pair would also remove the fresh
 * row of a racing link. Binds: earlier id, primary id, user id, executor id, user id.
 */
export const DELETE_PAIR_PEER_SQL = `DELETE FROM desktop_peers WHERE id = ? AND state = 'revoked'
  AND EXISTS (SELECT 1 FROM desktops WHERE id = ? AND user_id = ? AND revoked_at IS NULL)
  AND EXISTS (SELECT 1 FROM desktops WHERE id = ? AND user_id = ? AND revoked_at IS NULL)`;
/** Creates the pending link with its claim ticket when both desktops are the caller's and live. */
export const INSERT_PEER_SQL = `INSERT INTO desktop_peers (id, user_id, primary_desktop_id, executor_desktop_id, state, created_at, updated_at, claim_hash, claim_expires_at)
  SELECT ?, ?, ?, ?, 'pending', ?, ?, ?, ? WHERE EXISTS (SELECT 1 FROM desktops WHERE id = ? AND user_id = ? AND revoked_at IS NULL)
  AND EXISTS (SELECT 1 FROM desktops WHERE id = ? AND user_id = ? AND revoked_at IS NULL)`;
export const REQUEST_PEER_PERMISSION_SQL = "UPDATE desktop_peers SET requested_permission = ?, updated_at = ? WHERE id = ? AND state != 'revoked'";
export const REVOKE_PEER_SQL = "UPDATE desktop_peers SET state = 'revoked', revoked_at = ?1, updated_at = ?1 WHERE id = ?2 AND state != 'revoked'";
export const REVOKE_PEER_TOKENS_SQL = "UPDATE peer_tokens SET revoked_at = ? WHERE peer_id = ? AND revoked_at IS NULL";
/** Executor report `confirmed`: sets permission and `confirmed_at`; a matching request is fulfilled. */
export const CONFIRM_PEER_SQL = `UPDATE desktop_peers SET state = 'confirmed', permission = ?1, confirmed_at = coalesce(confirmed_at, ?2), updated_at = ?2,
  requested_permission = CASE WHEN requested_permission = ?1 THEN NULL ELSE requested_permission END
  WHERE id = ?3 AND executor_desktop_id = ?4 AND state != 'revoked'`;
/** Executor report `pending`: back to waiting, permission cleared. */
export const PENDING_PEER_SQL = "UPDATE desktop_peers SET state = 'pending', permission = NULL, confirmed_at = NULL, updated_at = ? WHERE id = ? AND executor_desktop_id = ? AND state != 'revoked'";
/**
 * Single use: only one caller changes the row, and only for the primary desktop the link is for. Both desktops must
 * be live and belong to the link's user. Binds: now, peer id, primary desktop id, ticket hash.
 */
export const CLAIM_PEER_SQL = `UPDATE desktop_peers SET claim_used_at = ?1, updated_at = ?1 WHERE id = ?2 AND primary_desktop_id = ?3 AND claim_hash = ?4 AND claim_used_at IS NULL AND claim_expires_at >= ?1 AND state != 'revoked'
  AND EXISTS (SELECT 1 FROM desktops d WHERE d.id = desktop_peers.primary_desktop_id AND d.user_id = desktop_peers.user_id AND d.revoked_at IS NULL)
  AND EXISTS (SELECT 1 FROM desktops d WHERE d.id = desktop_peers.executor_desktop_id AND d.user_id = desktop_peers.user_id AND d.revoked_at IS NULL)`;
/** Written only when the claim above changed a row (`changes()`). Binds: token id, peer id, token hash, now. */
export const INSERT_PEER_TOKEN_SQL = "INSERT INTO peer_tokens (id, peer_id, token_hash, created_at) SELECT ?, ?, ?, ? WHERE changes() > 0";
/** A claim replaces the peer's earlier tokens. Binds: now, peer id, new token id, new token id. */
export const REVOKE_OLD_PEER_TOKENS_SQL = "UPDATE peer_tokens SET revoked_at = ? WHERE peer_id = ? AND id != ? AND revoked_at IS NULL AND EXISTS (SELECT 1 FROM peer_tokens WHERE id = ?)";

export interface WebRow {
  id: string;
  primary_desktop_id: string;
  executor_desktop_id: string;
  primary_name: string;
  executor_name: string;
  primary_fingerprint: string;
  state: "pending" | "confirmed" | "revoked";
  permission: "read" | "control" | null;
  requested_permission: "read" | "control" | null;
  confirmed_at: number | null;
  created_at: number;
  updated_at: number;
  claimable: number;
}

export function toPeer(row: WebRow, desktopId: string) {
  return {
    peerId: row.id,
    role: row.executor_desktop_id === desktopId ? ("executor" as const) : ("primary" as const),
    primaryDesktopId: row.primary_desktop_id,
    primaryName: row.primary_name,
    primaryFingerprint: row.primary_fingerprint,
    executorDesktopId: row.executor_desktop_id,
    executorName: row.executor_name,
    state: row.state,
    permission: row.permission,
    requestedPermission: row.requested_permission,
    claimable: row.claimable === 1,
    confirmedAt: row.confirmed_at,
    createdAt: row.created_at,
    updatedAt: row.updated_at,
  };
}

export const notFound = (c: AppContext, what = "Desktop"): Response => apiError(c, 404, "not_found", `${what} not found`);

export async function ownsDesktop(c: AppContext, desktopId: string, userId: string): Promise<boolean> {
  return (await c.env.DB.prepare(OWN_DESKTOP_SQL).bind(desktopId, userId).first()) !== null;
}

/** Tells both desktops to re-read their peer links (best effort). */
async function notifyBoth(c: AppContext, primaryId: string, executorId: string): Promise<void> {
  await Promise.all([notifyGrants(c.env, executorId), notifyGrants(c.env, primaryId)]);
}

/**
 * `POST /api/desktops/:id/peers {primaryDesktopId}` (fresh; `:id` is the executor). Links one of the user's other
 * desktops as a primary. The pair gets a new `pending` row with a new peer id (an earlier row of the pair is deleted and
 * its sockets closed, so a re-link always starts from nothing) and a single-use claim ticket, shown once. Only the
 * SHA-256 of the ticket is stored.
 */
export const linkPeer: Handler<AppEnv> = async (c) => {
  const { user } = requireAuth(c);
  const executorId = c.req.param("id") ?? "";
  const body = LinkPeerBody.safeParse(await c.req.json().catch(() => null));
  if (!body.success) return apiError(c, 400, "invalid", "Invalid peer link request");
  const primaryId = body.data.primaryDesktopId;
  if (primaryId === executorId) return apiError(c, 400, "invalid", "A desktop cannot be its own primary");
  if (!(await ownsDesktop(c, executorId, user.id))) return notFound(c);
  if (!(await ownsDesktop(c, primaryId, user.id))) return notFound(c, "Primary desktop");

  // The earlier row of the pair holds the unique (primary, executor) index, so the new row can only be inserted once the
  // earlier one is gone. It is not deleted before its sockets are closed: it is first revoked (final, with its tokens) in
  // one batch, then the room must confirm the close, and only then does the delete and the insert run in one batch. If the
  // room fails the answer is 502 and the revoked row stays, so a retry finds it revoked and tries the room again; the
  // peer link never reads as gone while a socket of it may still be open.
  const earlier = await c.env.DB.prepare(PAIR_PEER_SQL).bind(primaryId, executorId, user.id).first<{ id: string }>();
  if (earlier) {
    const at = nowSeconds();
    const [revoked] = await c.env.DB.batch([
      c.env.DB.prepare(REVOKE_PEER_SQL).bind(at, earlier.id),
      c.env.DB.prepare(REVOKE_PEER_TOKENS_SQL).bind(at, earlier.id),
    ]);
    if (!(await revokeInRoomsChecked(c.env, [executorId], { deviceId: earlier.id }, PEER_REVOKED_CODE))) {
      // The earlier link is revoked for good now: record it and tell both desktops, as a plain revoke does.
      if (revoked?.meta.changes === 1) {
        await writeAudit(c.env, { action: "peer.revoke", actorUserId: user.id, targetType: "peer", targetId: earlier.id, meta: { peerId: earlier.id, executorDesktopId: executorId } });
      }
      await notifyBoth(c, primaryId, executorId);
      return apiError(c, 502, "internal", "The earlier link could not be closed; try again");
    }
  }
  const peerId = crypto.randomUUID();
  const ticket = randomToken(32);
  const now = nowSeconds();
  const expiresAt = now + PEER_CLAIM_TTL_SECONDS;
  // Without an earlier row nothing is deleted: a racing link that inserted first makes the unique index reject this
  // insert, which is a 409. With one, only that row (by id) is deleted, never the fresh row of a racing link.
  const statements = earlier ? [c.env.DB.prepare(DELETE_PAIR_PEER_SQL).bind(earlier.id, primaryId, user.id, executorId, user.id)] : [];
  const insertAt = statements.length;
  statements.push(
    c.env.DB.prepare(INSERT_PEER_SQL).bind(peerId, user.id, primaryId, executorId, now, now, await sha256Hex(ticket), expiresAt, primaryId, user.id, executorId, user.id),
    auditStatement(c.env, { action: "peer.link", actorUserId: user.id, targetType: "peer", targetId: peerId, meta: { peerId, primaryDesktopId: primaryId, executorDesktopId: executorId } }, PREVIOUS_CHANGED),
  );
  let results: D1Result[];
  try {
    results = await c.env.DB.batch(statements);
  } catch (error) {
    if (/UNIQUE|constraint/i.test(String(error))) return apiError(c, 409, "conflict", "The desktops were linked again meanwhile; try again");
    throw error;
  }
  // A failed insert means the delete was guarded out too (a desktop was revoked meanwhile): the earlier row stays, revoked.
  if (results[insertAt]?.meta.changes !== 1) return notFound(c);
  await notifyBoth(c, primaryId, executorId);
  const row = await c.env.DB.prepare(GET_PEER_SQL).bind(now, user.id, executorId, peerId).first<WebRow>();
  if (!row) return notFound(c, "Peer");
  return respond(c, LinkPeerResponse, { peer: toPeer(row, executorId), claim: { ticket, expiresAt } }, 201);
};

/** `GET /api/desktops/:id/peers`: the links of a desktop, as primary or as executor. */
export const listPeers: Handler<AppEnv> = async (c) => {
  const { user } = requireAuth(c);
  const desktopId = c.req.param("id") ?? "";
  if (!(await ownsDesktop(c, desktopId, user.id))) return notFound(c);
  const list = await c.env.DB.prepare(LIST_PEERS_SQL).bind(nowSeconds(), user.id, desktopId).all<WebRow>();
  return respond(c, PeersResponse, { peers: list.results.map((row) => toPeer(row, desktopId)) });
};

/**
 * `PUT /api/desktops/:id/peers/:peerId`. `requestedPermission` only records a request (the executor applies it); the
 * server never writes `permission` or `confirmed`. `state: "revoked"` needs a fresh session, revokes the peer token and
 * closes the peer's sockets (4003) at once; it wins when both fields are sent. An empty body is 400.
 */
export const putPeer: Handler<AppEnv> = async (c) => {
  const { user } = requireAuth(c);
  const desktopId = c.req.param("id") ?? "";
  const peerId = c.req.param("peerId") ?? "";
  const body = PutPeerBody.safeParse(await c.req.json().catch(() => null));
  if (!body.success || (body.data.requestedPermission === undefined && body.data.state === undefined)) return apiError(c, 400, "invalid", "Invalid peer update");
  if (body.data.state === "revoked") {
    const stale = requireFresh(c);
    if (stale) return stale;
  }
  if (!(await ownsDesktop(c, desktopId, user.id))) return notFound(c);
  const now = nowSeconds();
  const before = await c.env.DB.prepare(GET_PEER_SQL).bind(now, user.id, desktopId, peerId).first<WebRow>();
  if (!before) return notFound(c, "Peer");
  const executorId = before.executor_desktop_id;

  if (body.data.state === "revoked") {
    const [revoked] = await c.env.DB.batch([
      c.env.DB.prepare(REVOKE_PEER_SQL).bind(now, peerId),
      auditStatement(c.env, { action: "peer.revoke", actorUserId: user.id, targetType: "peer", targetId: peerId, meta: { peerId, executorDesktopId: executorId } }, PREVIOUS_CHANGED),
      // After the audit row, which reads `changes()` of the revoke above. Idempotent.
      c.env.DB.prepare(REVOKE_PEER_TOKENS_SQL).bind(now, peerId),
    ]);
    // Also when D1 already shows the revocation: the room call of the first request may have failed (idempotent).
    if (revoked?.meta.changes === 1 || before.state === "revoked") await revokeInRooms(c.env, [executorId], { deviceId: peerId }, PEER_REVOKED_CODE);
  } else {
    if (before.state === "revoked") return apiError(c, 409, "conflict", "Peer is revoked");
    const requested = body.data.requestedPermission as "read" | "control";
    const [updated] = await c.env.DB.batch([
      c.env.DB.prepare(REQUEST_PEER_PERMISSION_SQL).bind(requested, now, peerId),
      auditStatement(c.env, { action: "peer.scope", actorUserId: user.id, targetType: "peer", targetId: peerId, meta: { peerId, executorDesktopId: executorId, requestedPermission: requested } }, PREVIOUS_CHANGED),
    ]);
    if (updated?.meta.changes === 0) return apiError(c, 409, "conflict", "Peer is revoked");
  }
  await notifyBoth(c, before.primary_desktop_id, executorId);
  const after = await c.env.DB.prepare(GET_PEER_SQL).bind(nowSeconds(), user.id, desktopId, peerId).first<WebRow>();
  return after ? respond(c, PeerResponse, { peer: toPeer(after, desktopId) }) : notFound(c, "Peer");
};

interface DesktopRow {
  id: string;
  primary_desktop_id: string;
  executor_desktop_id: string;
  primary_name: string;
  primary_public_key: string;
  primary_fingerprint: string;
  executor_name: string;
  executor_public_key: string;
  executor_fingerprint: string;
  state: "pending" | "confirmed" | "revoked";
  requested_permission: "read" | "control" | null;
  permission: "read" | "control" | null;
  claimable: number;
}

/** `GET /api/desktop/peers` (token `grants`): every link this desktop is part of, as primary or as executor, with the public keys. */
export const desktopPeers: Handler<AppEnv> = async (c) => {
  const auth = await requireDesktopToken(c, "grants");
  if (auth instanceof Response) return auth;
  const list = await c.env.DB.prepare(DESKTOP_PEERS_SQL).bind(nowSeconds(), auth.desktopId).all<DesktopRow>();
  return respond(c, DesktopPeersResponse, {
    peers: list.results.map((r) => ({
      peerId: r.id,
      role: r.executor_desktop_id === auth.desktopId ? ("executor" as const) : ("primary" as const),
      primaryDesktopId: r.primary_desktop_id,
      primaryName: r.primary_name,
      primaryPublicKey: r.primary_public_key,
      primaryFingerprint: r.primary_fingerprint,
      executorDesktopId: r.executor_desktop_id,
      executorName: r.executor_name,
      executorPublicKey: r.executor_public_key,
      executorFingerprint: r.executor_fingerprint,
      state: r.state,
      requestedPermission: r.requested_permission,
      permission: r.permission,
      claimable: r.claimable === 1,
    })),
  });
};

/**
 * `POST /api/desktop/peers/:peerId/claim {ticket}` (token `grants`): the primary exchanges the unused, unexpired claim
 * ticket for its peer token, once. Any failure is 404. The peer token (256 random bits) is stored only as its SHA-256
 * and replaces the earlier tokens of the link.
 */
export const claimPeer: Handler<AppEnv> = async (c) => {
  const auth = await requireDesktopToken(c, "grants");
  if (auth instanceof Response) return auth;
  const peerId = c.req.param("peerId") ?? "";
  const body = ClaimPeerBody.safeParse(await c.req.json().catch(() => null));
  if (!body.success) return apiError(c, 400, "invalid", "Invalid ticket");
  // The link of this primary (the audit row names the executor); any other id is the same 404 as a wrong ticket.
  const link = await c.env.DB.prepare("SELECT executor_desktop_id FROM desktop_peers WHERE id = ? AND primary_desktop_id = ?").bind(peerId, auth.desktopId).first<{ executor_desktop_id: string }>();
  if (!link) return apiError(c, 404, "not_found", "Ticket not found");
  const now = nowSeconds();
  const token = randomToken(32);
  const tokenId = crypto.randomUUID();
  const results = await c.env.DB.batch([
    c.env.DB.prepare(CLAIM_PEER_SQL).bind(now, peerId, auth.desktopId, await sha256Hex(body.data.ticket)),
    // Right after the claim, whose `changes()` it reads: written only by the one request that won it. Then the token
    // insert reads the `changes()` of this row, which is 1 exactly when the audit row was written.
    auditStatement(c.env, { action: "peer.claim", actorKind: "desktop", actorUserId: auth.userId, targetType: "peer", targetId: peerId, meta: { peerId, primaryDesktopId: auth.desktopId, executorDesktopId: link.executor_desktop_id } }, PREVIOUS_CHANGED),
    c.env.DB.prepare(INSERT_PEER_TOKEN_SQL).bind(tokenId, peerId, await sha256Hex(token), now),
    c.env.DB.prepare(REVOKE_OLD_PEER_TOKENS_SQL).bind(now, peerId, tokenId, tokenId),
  ]);
  if (results[0]?.meta.changes !== 1) return apiError(c, 404, "not_found", "Ticket not found");
  return respond(c, ClaimPeerResponse, { peerToken: token, executorDesktopId: link.executor_desktop_id });
};

/**
 * `POST /api/desktop/peers/:peerId/state` (token `grants`): the only route that sets `confirmed` and `permission`, and
 * only the executor desktop of the link may call it (anyone else gets 404). A link the server revoked cannot be
 * resurrected (409); reporting `revoked` for it is accepted. A reported `revoked` revokes the peer token and closes the
 * peer's sockets (4003).
 */
export const desktopPeerState: Handler<AppEnv> = async (c) => {
  const auth = await requireDesktopToken(c, "grants");
  if (auth instanceof Response) return auth;
  const peerId = c.req.param("peerId") ?? "";
  const body = DesktopPeerStateBody.safeParse(await c.req.json().catch(() => null));
  if (!body.success) return apiError(c, 400, "invalid", "Invalid peer state");
  const { state, permission } = body.data;
  if (state === "confirmed" && permission === undefined) return apiError(c, 400, "invalid", "permission is required for confirmed");

  const current = await c.env.DB.prepare(EXECUTOR_PEER_SQL).bind(auth.desktopId, peerId).first<{ primary_desktop_id: string; state: string; permission: string | null; requested_permission: string | null }>();
  if (!current) return notFound(c, "Peer");
  if (current.state === "revoked") {
    // Idempotent: make sure the room has closed that peer, no D1 write.
    if (state === "revoked") {
      await revokeInRooms(c.env, [auth.desktopId], { deviceId: peerId }, PEER_REVOKED_CODE);
      return c.json({ ok: true as const });
    }
    return apiError(c, 409, "conflict", "Peer is revoked on the server");
  }
  // Unchanged report: no UPDATE, no audit row, unless a `confirmed` report would clear a stale request for the permission already held.
  const clearsRequest = state === "confirmed" && current.requested_permission === permission;
  if (state === current.state && (state !== "confirmed" || permission === current.permission) && !clearsRequest) return c.json({ ok: true as const });

  const now = nowSeconds();
  const actor = { actorKind: "desktop" as const, actorUserId: auth.userId, targetType: "peer", targetId: peerId };
  const meta = { peerId, executorDesktopId: auth.desktopId };
  const statements: D1PreparedStatement[] = [];
  if (state === "revoked") {
    statements.push(
      c.env.DB.prepare(REVOKE_PEER_SQL).bind(now, peerId),
      auditStatement(c.env, { action: "peer.revoke", ...actor, meta }, PREVIOUS_CHANGED),
      // After the audit row, which reads `changes()` of the revoke above.
      c.env.DB.prepare(REVOKE_PEER_TOKENS_SQL).bind(now, peerId),
    );
  } else if (state === "confirmed") {
    const applied = permission as "read" | "control";
    // A first confirmation is `peer.confirm`; a later report with another permission is a scope change.
    const withPermission = { ...meta, permission: applied };
    statements.push(
      c.env.DB.prepare(CONFIRM_PEER_SQL).bind(applied, now, peerId, auth.desktopId),
      current.state === "confirmed"
        ? auditStatement(c.env, { action: "peer.scope", ...actor, meta: withPermission }, PREVIOUS_CHANGED)
        : auditStatement(c.env, { action: "peer.confirm", ...actor, meta: withPermission }, PREVIOUS_CHANGED),
    );
  } else {
    statements.push(c.env.DB.prepare(PENDING_PEER_SQL).bind(now, peerId, auth.desktopId), auditStatement(c.env, { action: "peer.scope", ...actor, meta }, PREVIOUS_CHANGED));
  }
  const [changed] = await c.env.DB.batch(statements);
  if (changed?.meta.changes === 0) return apiError(c, 409, "conflict", "Peer is revoked on the server");
  if (state === "revoked") await revokeInRooms(c.env, [auth.desktopId], { deviceId: peerId }, PEER_REVOKED_CODE);
  await notifyGrants(c.env, current.primary_desktop_id);
  return c.json({ ok: true as const });
};
