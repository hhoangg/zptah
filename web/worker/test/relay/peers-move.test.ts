// Change of primary (multi-desktop Chief phase 4): POST /api/desktops/:id/peers/:peerId/move. One batch revokes the old
// link and creates the pending one; nothing is inherited; a failed move changes nothing.
import { describe, expect, it } from "vitest";
import { sha256Hex } from "../../src/lib/crypto.ts";
import { MOVE_DELETE_PAIR_PEER_SQL, MOVE_INSERT_PEER_SQL, MOVE_REVOKE_PEER_SQL, MOVE_REVOKE_PEER_TOKENS_SQL } from "../../src/modules/peers/move.ts";
import { authedCall, loginAs } from "../support/accounts.ts";
import { env, fakeRoom, json, newAccount, pairDesktop, tokenCall, withEnv, type Account, type PairedDesktop } from "./support/api-support.ts";

interface Setup {
  room: ReturnType<typeof fakeRoom>;
  roomEnv: ReturnType<typeof withEnv>;
  mine: Account;
  executor: PairedDesktop;
  primary: PairedDesktop;
  other: PairedDesktop;
}

async function setup(): Promise<Setup> {
  const room = fakeRoom();
  const roomEnv = withEnv({ ROOM: room.namespace });
  const mine = await newAccount();
  const executor = await pairDesktop(mine, { machineName: "Workstation", testEnv: roomEnv });
  const primary = await pairDesktop(mine, { machineName: "Laptop", testEnv: roomEnv });
  const other = await pairDesktop(mine, { machineName: "Tablet", testEnv: roomEnv });
  return { room, roomEnv, mine, executor, primary, other };
}

const peersPath = (desktopId: string) => `/api/desktops/${desktopId}/peers`;
const movePath = (executorId: string, peerId: string) => `${peersPath(executorId)}/${peerId}/move`;

async function link(s: Setup, primaryId: string): Promise<{ peerId: string; ticket: string }> {
  const res = await authedCall(s.mine.session, peersPath(s.executor.desktopId), json({ primaryDesktopId: primaryId }), s.roomEnv);
  expect(res.status).toBe(201);
  const body = (await res.json()) as { peer: { peerId: string }; claim: { ticket: string } };
  return { peerId: body.peer.peerId, ticket: body.claim.ticket };
}

function move(s: Setup, peerId: string, primaryId: string, account: Pick<Account, "session"> = s.mine, executorId = s.executor.desktopId): Promise<Response> {
  return authedCall(account.session, movePath(executorId, peerId), json({ primaryDesktopId: primaryId }), s.roomEnv);
}

const claim = (s: Setup, token: string, peerId: string, ticket: string) => tokenCall(`/api/desktop/peers/${peerId}/claim`, token, json({ ticket }), s.roomEnv);
const report = (s: Setup, peerId: string, body: unknown) => tokenCall(`/api/desktop/peers/${peerId}/state`, s.executor.token, json(body), s.roomEnv);
const row = (peerId: string) => env.DB.prepare("SELECT * FROM desktop_peers WHERE id = ?").bind(peerId).first<Record<string, unknown>>();
const tokensOf = async (peerId: string) => (await env.DB.prepare("SELECT * FROM peer_tokens WHERE peer_id = ?").bind(peerId).all<Record<string, unknown>>()).results;
const auditRows = async (userId: string) =>
  (await env.DB.prepare("SELECT action, actor_kind, target_id, meta FROM audit_log WHERE actor_user_id = ? AND action LIKE 'peer.%' ORDER BY ts, rowid").bind(userId).all<{ action: string; actor_kind: string; target_id: string; meta: string }>()).results.map((r) => ({
    action: r.action,
    actorKind: r.actor_kind,
    targetId: r.target_id,
    meta: JSON.parse(r.meta) as Record<string, unknown>,
  }));

/** A confirmed link with a claimed token. */
async function confirmed(s: Setup, primary: PairedDesktop, permission: "read" | "control" = "control") {
  const l = await link(s, primary.desktopId);
  const claimed = await claim(s, primary.token, l.peerId, l.ticket);
  expect(claimed.status).toBe(200);
  expect((await report(s, l.peerId, { state: "confirmed", permission })).status).toBe(200);
  return l;
}

describe("POST /api/desktops/:id/peers/:peerId/move", () => {
  it("revokes the old link, its tokens and sockets, creates a pending link with a claim ticket, and audits peer.move once", async () => {
    const s = await setup();
    const old = await confirmed(s, s.primary);
    s.room.calls.revokes.length = 0;
    s.room.calls.notifies.length = 0;
    const res = await move(s, old.peerId, s.other.desktopId);
    expect(res.status).toBe(201);
    const body = (await res.json()) as { peer: Record<string, unknown> & { peerId: string }; claim: { ticket: string; expiresAt: number } };
    expect(body.peer).toMatchObject({ role: "executor", primaryDesktopId: s.other.desktopId, executorDesktopId: s.executor.desktopId, state: "pending", permission: null, requestedPermission: null, claimable: true, confirmedAt: null });
    expect(body.peer.peerId).not.toBe(old.peerId);

    expect(await row(old.peerId)).toMatchObject({ state: "revoked" });
    expect((await row(old.peerId))?.revoked_at).not.toBeNull();
    const oldTokens = await tokensOf(old.peerId);
    expect(oldTokens).toHaveLength(1);
    expect(oldTokens.every((t) => t.revoked_at !== null)).toBe(true);
    expect(s.room.calls.revokes).toContainEqual({ desktopId: s.executor.desktopId, target: { deviceId: old.peerId }, code: 4003 });
    expect([...new Set(s.room.calls.notifies)].sort()).toEqual([s.executor.desktopId, s.primary.desktopId, s.other.desktopId].sort());

    const stored = await row(body.peer.peerId);
    expect(stored).toMatchObject({ user_id: s.mine.user.id, state: "pending", permission: null, requested_permission: null, confirmed_at: null, claim_used_at: null, claim_hash: await sha256Hex(body.claim.ticket) });
    expect(JSON.stringify(stored)).not.toContain(body.claim.ticket);
    expect(body.claim.expiresAt).toBe(stored?.claim_expires_at);
    expect(await tokensOf(body.peer.peerId)).toEqual([]);

    // One audit event for the move, no peer.link or peer.revoke for it.
    const audit = await auditRows(s.mine.user.id);
    const moves = audit.filter((a) => a.action === "peer.move");
    expect(moves).toEqual([
      { action: "peer.move", actorKind: "user", targetId: body.peer.peerId, meta: { peerId: body.peer.peerId, fromPeerId: old.peerId, primaryDesktopId: s.other.desktopId, executorDesktopId: s.executor.desktopId } },
    ]);
    expect(audit.filter((a) => a.action === "peer.revoke")).toEqual([]);
    expect(JSON.stringify(audit)).not.toContain(body.claim.ticket);
  });

  it("needs a fresh passkey and changes nothing without it", async () => {
    const s = await setup();
    const old = await confirmed(s, s.primary);
    const stale = await loginAs(s.mine.user.id, { fresh: false });
    const res = await move(s, old.peerId, s.other.desktopId, { session: stale });
    expect(res.status).toBe(403);
    expect(await res.json()).toMatchObject({ code: "fresh_required" });
    expect(await row(old.peerId)).toMatchObject({ state: "confirmed" });
    expect((await env.DB.prepare("SELECT count(*) AS n FROM desktop_peers WHERE user_id = ?").bind(s.mine.user.id).first<{ n: number }>())?.n).toBe(1);
  });

  it("is 409 for a link that is already revoked and changes nothing", async () => {
    const s = await setup();
    const old = await confirmed(s, s.primary);
    expect((await authedCall(s.mine.session, `${peersPath(s.executor.desktopId)}/${old.peerId}`, json({ state: "revoked" }, "PUT"), s.roomEnv)).status).toBe(200);
    const res = await move(s, old.peerId, s.other.desktopId);
    expect(res.status).toBe(409);
    expect((await env.DB.prepare("SELECT count(*) AS n FROM desktop_peers WHERE user_id = ?").bind(s.mine.user.id).first<{ n: number }>())?.n).toBe(1);
    expect((await auditRows(s.mine.user.id)).filter((a) => a.action === "peer.move")).toEqual([]);
  });

  it("is 404 for another user's desktops, another executor's link, and an unknown link", async () => {
    const s = await setup();
    const old = await confirmed(s, s.primary);
    const theirs = await newAccount();
    const theirDesktop = await pairDesktop(theirs);
    expect((await move(s, old.peerId, theirDesktop.desktopId)).status).toBe(404);
    expect((await move(s, old.peerId, s.other.desktopId, theirs)).status).toBe(404);
    // The link is the executor's: asking through another desktop of the user finds nothing.
    expect((await move(s, old.peerId, s.other.desktopId, s.mine, s.primary.desktopId)).status).toBe(404);
    expect((await move(s, crypto.randomUUID(), s.other.desktopId)).status).toBe(404);
    expect((await move(s, old.peerId, crypto.randomUUID())).status).toBe(404);
    expect(await row(old.peerId)).toMatchObject({ state: "confirmed" });
  });

  it("is 400 for the same primary as the old link, for the executor as primary and for a bad body", async () => {
    const s = await setup();
    const old = await confirmed(s, s.primary);
    expect((await move(s, old.peerId, s.primary.desktopId)).status).toBe(400);
    expect((await move(s, old.peerId, s.executor.desktopId)).status).toBe(400);
    expect((await authedCall(s.mine.session, movePath(s.executor.desktopId, old.peerId), json({}), s.roomEnv)).status).toBe(400);
    expect(await row(old.peerId)).toMatchObject({ state: "confirmed" });
  });

  it("leaves the old link untouched when the new primary is revoked", async () => {
    const s = await setup();
    const old = await confirmed(s, s.primary);
    await env.DB.prepare("UPDATE desktops SET revoked_at = 1 WHERE id = ?").bind(s.other.desktopId).run();
    s.room.calls.revokes.length = 0;
    expect((await move(s, old.peerId, s.other.desktopId)).status).toBe(404);
    expect(await row(old.peerId)).toMatchObject({ state: "confirmed", permission: "control", revoked_at: null });
    expect((await tokensOf(old.peerId)).every((t) => t.revoked_at === null)).toBe(true);
    expect(s.room.calls.revokes).toEqual([]);
    expect((await env.DB.prepare("SELECT count(*) AS n FROM desktop_peers WHERE user_id = ?").bind(s.mine.user.id).first<{ n: number }>())?.n).toBe(1);
    expect((await auditRows(s.mine.user.id)).filter((a) => a.action === "peer.move")).toEqual([]);
  });

  it("guards every statement of the batch: a race that revokes the new primary changes nothing", async () => {
    const s = await setup();
    const old = await confirmed(s, s.primary);
    const uid = s.mine.user.id;
    const ex = s.executor.desktopId;
    const newId = crypto.randomUUID();
    const oldLive = [old.peerId, ex, uid] as const;
    const statements = () => [
      env.DB.prepare(MOVE_DELETE_PAIR_PEER_SQL).bind(s.other.desktopId, ex, uid, s.other.desktopId, uid, ex, uid, ...oldLive),
      env.DB.prepare(MOVE_INSERT_PEER_SQL).bind(newId, uid, s.other.desktopId, ex, 5, 5, "hash", 605, s.other.desktopId, uid, ex, uid, ...oldLive),
      env.DB.prepare(MOVE_REVOKE_PEER_SQL).bind(6, old.peerId, newId),
      env.DB.prepare(MOVE_REVOKE_PEER_TOKENS_SQL).bind(6, old.peerId, newId),
    ];
    // The new primary was revoked after the handler's check.
    await env.DB.prepare("UPDATE desktops SET revoked_at = 1 WHERE id = ?").bind(s.other.desktopId).run();
    const failed = await env.DB.batch(statements());
    expect(failed.map((r) => r.meta.changes)).toEqual([0, 0, 0, 0]);
    expect(await row(old.peerId)).toMatchObject({ state: "confirmed", revoked_at: null });
    expect((await tokensOf(old.peerId)).every((t) => t.revoked_at === null)).toBe(true);
    expect(await row(newId)).toBeNull();
    // The old link revoked meanwhile (a race with a revoke): the insert is guarded out too.
    await env.DB.prepare("UPDATE desktops SET revoked_at = NULL WHERE id = ?").bind(s.other.desktopId).run();
    await env.DB.prepare("UPDATE desktop_peers SET state = 'revoked', revoked_at = 4 WHERE id = ?").bind(old.peerId).run();
    expect((await env.DB.batch(statements())).map((r) => r.meta.changes)).toEqual([0, 0, 0, 0]);
    expect(await row(newId)).toBeNull();
    // Everything live: all four statements run.
    await env.DB.prepare("UPDATE desktop_peers SET state = 'confirmed', revoked_at = NULL WHERE id = ?").bind(old.peerId).run();
    expect((await env.DB.batch(statements())).map((r) => r.meta.changes)).toEqual([0, 1, 1, 1]);
    expect(await row(old.peerId)).toMatchObject({ state: "revoked" });
    expect(await row(newId)).toMatchObject({ state: "pending" });
  });

  it("replaces an earlier revoked row of the new pair, closes its socket, and the moved-back link starts from nothing", async () => {
    const s = await setup();
    const first = await confirmed(s, s.primary, "control");
    const second = await move(s, first.peerId, s.other.desktopId);
    const secondId = ((await second.json()) as { peer: { peerId: string } }).peer.peerId;
    expect((await report(s, secondId, { state: "confirmed", permission: "control" })).status).toBe(200);
    s.room.calls.revokes.length = 0;
    // Moving back to the first primary: its revoked row is replaced.
    const back = await move(s, secondId, s.primary.desktopId);
    expect(back.status).toBe(201);
    const backBody = (await back.json()) as { peer: { peerId: string; permission: unknown; requestedPermission: unknown } };
    expect(backBody.peer.peerId).not.toBe(first.peerId);
    expect(backBody.peer).toMatchObject({ permission: null, requestedPermission: null });
    expect(await row(first.peerId)).toBeNull();
    expect(await row(secondId)).toMatchObject({ state: "revoked" });
    expect(s.room.calls.revokes).toContainEqual({ desktopId: s.executor.desktopId, target: { deviceId: first.peerId }, code: 4003 });
    expect(s.room.calls.revokes).toContainEqual({ desktopId: s.executor.desktopId, target: { deviceId: secondId }, code: 4003 });
  });

  it("inherits nothing: a requested permission and a confirmed permission are not carried over", async () => {
    const s = await setup();
    const old = await confirmed(s, s.primary, "control");
    expect((await authedCall(s.mine.session, `${peersPath(s.executor.desktopId)}/${old.peerId}`, json({ requestedPermission: "read" }, "PUT"), s.roomEnv)).status).toBe(200);
    const res = await move(s, old.peerId, s.other.desktopId);
    expect(res.status).toBe(201);
    const newId = ((await res.json()) as { peer: { peerId: string } }).peer.peerId;
    expect(await row(newId)).toMatchObject({ state: "pending", permission: null, requested_permission: null, confirmed_at: null });
  });

  it("cannot claim the old link's ticket after the move, while the new ticket works for the new primary only", async () => {
    const s = await setup();
    const old = await link(s, s.primary.desktopId);
    const res = await move(s, old.peerId, s.other.desktopId);
    expect(res.status).toBe(201);
    const body = (await res.json()) as { peer: { peerId: string }; claim: { ticket: string } };
    expect((await claim(s, s.primary.token, old.peerId, old.ticket)).status).toBe(404);
    expect((await claim(s, s.primary.token, body.peer.peerId, body.claim.ticket)).status).toBe(404);
    expect((await claim(s, s.other.token, body.peer.peerId, body.claim.ticket)).status).toBe(200);
  });
});
