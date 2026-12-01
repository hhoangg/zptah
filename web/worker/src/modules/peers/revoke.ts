// Shared by the peers routes and by the routes that end or replace a desktop (unpair, delete, re-pair): the SQL that
// revokes peer tokens and resets or revokes peer rows, and the room calls that close the peer sockets afterwards.
// A foreign key cascade only deletes rows, it never revokes a token, so each of those batches names the tokens itself.
import type { Env } from "../../env.ts";
import { revokeInRooms } from "../../relay/rooms.ts";

/** Close code of a revoked peer socket (the same 4003 as a revoked device). */
export const PEER_REVOKED_CODE = 4003;

/** Peer rows where `desktop` is the primary and the link is not revoked: the sockets live in the executors' rooms. Index `desktop_peers_pair_unique`. */
export const PRIMARY_PEERS_SQL = "SELECT id, executor_desktop_id FROM desktop_peers WHERE primary_desktop_id = ? AND state != 'revoked'";
/** Revokes the tokens of every peer link a desktop is part of, as primary or executor. Binds: now, desktop id, desktop id. */
export const REVOKE_DESKTOP_PEER_TOKENS_SQL =
  "UPDATE peer_tokens SET revoked_at = ? WHERE revoked_at IS NULL AND peer_id IN (SELECT id FROM desktop_peers WHERE primary_desktop_id = ? OR executor_desktop_id = ?)";
/** Revokes the tokens of the peer links where the desktop is the primary. Binds: now, desktop id. */
export const REVOKE_PRIMARY_PEER_TOKENS_SQL =
  "UPDATE peer_tokens SET revoked_at = ? WHERE revoked_at IS NULL AND peer_id IN (SELECT id FROM desktop_peers WHERE primary_desktop_id = ?)";
/** The primary was unpaired or re-paired: every non-revoked row of that primary goes back to `pending`, and its claim ticket is gone. Binds: now, desktop id. */
export const RESET_PRIMARY_PEERS_SQL =
  "UPDATE desktop_peers SET state = 'pending', permission = NULL, requested_permission = NULL, confirmed_at = NULL, claim_hash = NULL, claim_expires_at = NULL, claim_used_at = NULL, updated_at = ? WHERE primary_desktop_id = ? AND state != 'revoked'";
/**
 * The executor was unpaired or re-paired (its key is new): the claim tickets of the links it serves are void, so a ticket
 * minted for the old key cannot be claimed against the new one. A ticket is only a hash, so clearing it is enough. Binds: desktop id.
 */
export const CLEAR_EXECUTOR_CLAIMS_SQL = "UPDATE desktop_peers SET claim_hash = NULL, claim_expires_at = NULL WHERE executor_desktop_id = ? AND claim_hash IS NOT NULL";
/** A desktop was deleted: every link it is part of is revoked. Binds: now, now, desktop id, desktop id. */
export const REVOKE_DESKTOP_PEERS_SQL =
  "UPDATE desktop_peers SET state = 'revoked', revoked_at = ?, updated_at = ? WHERE (primary_desktop_id = ? OR executor_desktop_id = ?) AND state != 'revoked'";

export interface PrimaryPeer {
  id: string;
  executor_desktop_id: string;
}

/** The live peer links of a primary desktop, read before a batch that ends or replaces it. */
export async function primaryPeersOf(env: Pick<Env, "DB">, desktopId: string): Promise<PrimaryPeer[]> {
  const rows = await env.DB.prepare(PRIMARY_PEERS_SQL).bind(desktopId).all<PrimaryPeer>();
  return rows.results;
}

/** Closes (4003) the sockets of these peer links in their executors' rooms; the room remembers each peer id. Best effort, like every room call. */
export async function closePeerSockets(env: Pick<Env, "ROOM">, peers: readonly PrimaryPeer[]): Promise<void> {
  await Promise.all(peers.map((peer) => revokeInRooms(env, [peer.executor_desktop_id], { deviceId: peer.id }, PEER_REVOKED_CODE)));
}
