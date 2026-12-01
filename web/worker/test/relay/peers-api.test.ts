// Peer routes (multi-desktop Chief): link, claim, list, state and revoke, the tokens, and what ending a desktop does to them.
import { afterEach, describe, expect, it, vi } from "vitest";
import { sha256Hex } from "../../src/lib/crypto.ts";
import { DELETE_PAIR_PEER_SQL, PEER_CLAIM_TTL_SECONDS } from "../../src/modules/peers/handlers.ts";
import { TOKEN_SCOPES } from "../../src/modules/desktops/token.ts";
import { authedCall, loginAs } from "../support/accounts.ts";
import { env, fakeRoom, json, newAccount, pairDesktop, tokenCall, withEnv, type Account, type PairedDesktop } from "./support/api-support.ts";

afterEach(() => vi.useRealTimers());

interface Setup {
  room: ReturnType<typeof fakeRoom>;
  roomEnv: ReturnType<typeof withEnv>;
  mine: Account;
  executor: PairedDesktop;
  primary: PairedDesktop;
}

async function setup(): Promise<Setup> {
  const room = fakeRoom();
  const roomEnv = withEnv({ ROOM: room.namespace });
  const mine = await newAccount();
  const executor = await pairDesktop(mine, { machineName: "Workstation", testEnv: roomEnv });
  const primary = await pairDesktop(mine, { machineName: "Laptop", testEnv: roomEnv });
  return { room, roomEnv, mine, executor, primary };
}

interface Linked {
  peerId: string;
  ticket: string;
  expiresAt: number;
}

const peersPath = (desktopId: string) => `/api/desktops/${desktopId}/peers`;

function link(s: Setup, executorId = s.executor.desktopId, primaryId = s.primary.desktopId, account: Pick<Account, "session"> = s.mine): Promise<Response> {
  return authedCall(account.session, peersPath(executorId), json({ primaryDesktopId: primaryId }), s.roomEnv);
}

async function linked(s: Setup): Promise<Linked> {
  const res = await link(s);
  expect(res.status).toBe(201);
  const body = (await res.json()) as { peer: { peerId: string }; claim: { ticket: string; expiresAt: number } };
  return { peerId: body.peer.peerId, ticket: body.claim.ticket, expiresAt: body.claim.expiresAt };
}

const claim = (s: Setup, token: string, peerId: string, ticket: string) => tokenCall(`/api/desktop/peers/${peerId}/claim`, token, json({ ticket }), s.roomEnv);
const report = (s: Setup, token: string, peerId: string, body: unknown) => tokenCall(`/api/desktop/peers/${peerId}/state`, token, json(body), s.roomEnv);
const row = (peerId: string) => env.DB.prepare("SELECT * FROM desktop_peers WHERE id = ?").bind(peerId).first<Record<string, unknown>>();
const tokensOf = async (peerId: string) => (await env.DB.prepare("SELECT * FROM peer_tokens WHERE peer_id = ?").bind(peerId).all<Record<string, unknown>>()).results;
const auditOf = async (peerId: string) =>
  (await env.DB.prepare("SELECT action, actor_kind, meta FROM audit_log WHERE target_id = ? AND action LIKE 'peer.%' ORDER BY ts, rowid").bind(peerId).all<{ action: string; actor_kind: string; meta: string }>()).results.map((r) => ({ action: r.action, actorKind: r.actor_kind, meta: JSON.parse(r.meta) as Record<string, unknown> }));

/** Links, claims and has the executor confirm: a working link. */
async function confirmedLink(s: Setup, permission: "read" | "control" = "read") {
  const l = await linked(s);
  const claimed = await claim(s, s.primary.token, l.peerId, l.ticket);
  expect(claimed.status).toBe(200);
  const { peerToken } = (await claimed.json()) as { peerToken: string };
  expect((await report(s, s.executor.token, l.peerId, { state: "confirmed", permission })).status).toBe(200);
  return { ...l, peerToken };
}

describe("token scopes are unchanged", () => {
  it("keeps TOKEN_SCOPES at relay, push and grants, and a pairing mints exactly those", async () => {
    expect(TOKEN_SCOPES).toBe("relay push grants");
    const s = await setup();
    const scopes = await env.DB.prepare("SELECT scope FROM desktop_tokens WHERE desktop_id = ?").bind(s.executor.desktopId).all<{ scope: string }>();
    expect(scopes.results.map((r) => r.scope)).toEqual(["relay push grants"]);
  });
});

describe("POST /api/desktops/:id/peers", () => {
  it("creates a pending link with a claim ticket shown once, stores only its SHA-256, and audits peer.link", async () => {
    const s = await setup();
    s.room.calls.notifies.length = 0;
    const res = await link(s);
    expect(res.status).toBe(201);
    const body = (await res.json()) as { peer: Record<string, unknown>; claim: { ticket: string; expiresAt: number } };
    expect(body.peer).toMatchObject({
      role: "executor",
      primaryDesktopId: s.primary.desktopId,
      primaryName: "Laptop",
      executorDesktopId: s.executor.desktopId,
      executorName: "Workstation",
      state: "pending",
      permission: null,
      requestedPermission: null,
      claimable: true,
      confirmedAt: null,
    });
    const stored = await row(body.peer.peerId as string);
    expect(stored).toMatchObject({ user_id: s.mine.user.id, state: "pending", claim_hash: await sha256Hex(body.claim.ticket), claim_used_at: null });
    expect((stored?.claim_expires_at as number) - (stored?.created_at as number)).toBe(PEER_CLAIM_TTL_SECONDS);
    expect(PEER_CLAIM_TTL_SECONDS).toBe(600);
    expect(body.claim.expiresAt).toBe(stored?.claim_expires_at);
    expect(JSON.stringify(stored)).not.toContain(body.claim.ticket);
    expect(await auditOf(body.peer.peerId as string)).toEqual([{ action: "peer.link", actorKind: "user", meta: { peerId: body.peer.peerId, primaryDesktopId: s.primary.desktopId, executorDesktopId: s.executor.desktopId } }]);
    expect(JSON.stringify(await auditOf(body.peer.peerId as string))).not.toContain(body.claim.ticket);
    expect([...s.room.calls.notifies].sort()).toEqual([s.executor.desktopId, s.primary.desktopId].sort());
  });

  it("needs a fresh passkey and creates nothing without it", async () => {
    const s = await setup();
    const stale = await loginAs(s.mine.user.id, { fresh: false });
    const res = await link(s, s.executor.desktopId, s.primary.desktopId, { session: stale });
    expect(res.status).toBe(403);
    expect(await res.json()).toMatchObject({ code: "fresh_required" });
    expect((await env.DB.prepare("SELECT count(*) AS n FROM desktop_peers WHERE user_id = ?").bind(s.mine.user.id).first<{ n: number }>())?.n).toBe(0);
  });

  it("is 404 for another user's desktop on either side and 400 for a desktop linked to itself", async () => {
    const s = await setup();
    const theirs = await newAccount();
    const theirDesktop = await pairDesktop(theirs);
    expect((await link(s, s.executor.desktopId, theirDesktop.desktopId)).status).toBe(404);
    expect((await link(s, theirDesktop.desktopId, s.primary.desktopId)).status).toBe(404);
    expect((await link(s, s.executor.desktopId, s.executor.desktopId)).status).toBe(400);
    expect((await link(s, s.executor.desktopId, crypto.randomUUID())).status).toBe(404);
    await env.DB.prepare("UPDATE desktops SET revoked_at = 1 WHERE id = ?").bind(s.primary.desktopId).run();
    expect((await link(s)).status).toBe(404);
    expect((await authedCall(s.mine.session, peersPath(s.executor.desktopId), json({}), s.roomEnv)).status).toBe(400);
  });

  it("links again with a new peer id: the old row and its tokens are gone and its sockets are closed", async () => {
    const s = await setup();
    const first = await confirmedLink(s);
    s.room.calls.revokes.length = 0;
    const second = await linked(s);
    expect(second.peerId).not.toBe(first.peerId);
    expect(await row(first.peerId)).toBeNull();
    expect(await tokensOf(first.peerId)).toEqual([]);
    expect(s.room.calls.revokes).toContainEqual({ desktopId: s.executor.desktopId, target: { deviceId: first.peerId }, code: 4003 });
    expect(await row(second.peerId)).toMatchObject({ state: "pending", permission: null });
    // The old ticket and the old token mean nothing now.
    expect((await claim(s, s.primary.token, first.peerId, first.ticket)).status).toBe(404);
  });

  it("revokes the earlier link and its tokens before closing its sockets, and answers 502 without a new row when the room fails", async () => {
    const s = await setup();
    const first = await confirmedLink(s);
    s.room.fail.revoke = true;
    s.room.calls.notifies.length = 0;
    const failed = await link(s);
    expect(failed.status).toBe(502);
    // The revoke is recorded and both desktops are told, even though the link failed.
    expect((await auditOf(first.peerId)).filter((a) => a.action === "peer.revoke")).toEqual([{ action: "peer.revoke", actorKind: "user", meta: { peerId: first.peerId, executorDesktopId: s.executor.desktopId } }]);
    expect([...s.room.calls.notifies].sort()).toEqual([s.executor.desktopId, s.primary.desktopId].sort());
    // The earlier row is not gone while a socket of it may be open: it is revoked, with its tokens.
    expect(await row(first.peerId)).toMatchObject({ state: "revoked" });
    expect((await tokensOf(first.peerId)).every((t) => t.revoked_at !== null)).toBe(true);
    const rows = await env.DB.prepare("SELECT id FROM desktop_peers WHERE primary_desktop_id = ? AND executor_desktop_id = ?").bind(s.primary.desktopId, s.executor.desktopId).all();
    expect(rows.results).toHaveLength(1);
    // The room is back: the retry closes the revoked row's sockets again and links.
    s.room.fail.revoke = false;
    const second = await linked(s);
    expect(second.peerId).not.toBe(first.peerId);
    expect(await row(first.peerId)).toBeNull();
    expect(await row(second.peerId)).toMatchObject({ state: "pending" });
  });

  it("never deletes the earlier link when a desktop was revoked after the ownership check", async () => {
    const s = await setup();
    const first = await confirmedLink(s);
    await env.DB.prepare("UPDATE desktop_peers SET state = 'revoked' WHERE id = ?").bind(first.peerId).run();
    const del = (id: string) => env.DB.prepare(DELETE_PAIR_PEER_SQL).bind(id, s.primary.desktopId, s.mine.user.id, s.executor.desktopId, s.mine.user.id).run();
    // The race: the primary is revoked between the handler's check and the batch.
    await env.DB.prepare("UPDATE desktops SET revoked_at = 1 WHERE id = ?").bind(s.primary.desktopId).run();
    expect((await del(first.peerId)).meta.changes).toBe(0);
    expect(await row(first.peerId)).not.toBeNull();
    // Both desktops live: the delete still replaces the row.
    await env.DB.prepare("UPDATE desktops SET revoked_at = NULL WHERE id = ?").bind(s.primary.desktopId).run();
    await del(first.peerId);
    expect(await row(first.peerId)).toBeNull();
  });

  it("deletes only the revoked earlier row by id, so a second link does not delete the first one's fresh row", async () => {
    const s = await setup();
    const first = await confirmedLink(s);
    const second = await linked(s); // replaces `first`
    const del = (id: string) => env.DB.prepare(DELETE_PAIR_PEER_SQL).bind(id, s.primary.desktopId, s.mine.user.id, s.executor.desktopId, s.mine.user.id).run();
    // A racing request that saw `first` runs its delete after the other link finished: nothing matches.
    expect((await del(first.peerId)).meta.changes).toBe(0);
    expect(await row(second.peerId)).toMatchObject({ state: "pending" });
    // The fresh row is not revoked, so even its own id is not deletable by this statement.
    expect((await del(second.peerId)).meta.changes).toBe(0);
    expect(await row(second.peerId)).not.toBeNull();
  });

  it("keeps exactly one row when two links of a fresh pair race, and answers the loser 409", async () => {
    const s = await setup();
    const results = await Promise.all([link(s), link(s)]);
    const bodies = await Promise.all(results.map(async (r) => (r.status === 201 ? ((await r.json()) as { peer: { peerId: string } }).peer.peerId : null)));
    for (const r of results) expect([201, 409]).toContain(r.status);
    const rows = await env.DB.prepare("SELECT id FROM desktop_peers WHERE primary_desktop_id = ? AND executor_desktop_id = ?").bind(s.primary.desktopId, s.executor.desktopId).all<{ id: string }>();
    expect(rows.results).toHaveLength(1);
    expect(bodies).toContain(rows.results[0]?.id);
  });
});

describe("GET /api/desktops/:id/peers", () => {
  it("lists the link for both desktops, with the role of the listed one, and nothing for a stranger", async () => {
    const s = await setup();
    const l = await linked(s);
    const asExecutor = (await (await authedCall(s.mine.session, peersPath(s.executor.desktopId), {}, s.roomEnv)).json()) as { peers: Record<string, unknown>[] };
    const asPrimary = (await (await authedCall(s.mine.session, peersPath(s.primary.desktopId), {}, s.roomEnv)).json()) as { peers: Record<string, unknown>[] };
    expect(asExecutor.peers).toHaveLength(1);
    expect(asExecutor.peers[0]).toMatchObject({ peerId: l.peerId, role: "executor", state: "pending", claimable: true });
    expect(asPrimary.peers[0]).toMatchObject({ peerId: l.peerId, role: "primary" });
    expect(typeof asExecutor.peers[0]?.primaryFingerprint).toBe("string");
    expect(JSON.stringify(asExecutor)).not.toContain(l.ticket);
    const stranger = await newAccount();
    expect((await authedCall(stranger.session, peersPath(s.executor.desktopId), {}, s.roomEnv)).status).toBe(404);
  });

  it("reads revoked when a desktop of the link was revoked", async () => {
    const s = await setup();
    const l = await confirmedLink(s);
    await env.DB.prepare("UPDATE desktops SET revoked_at = 5 WHERE id = ?").bind(s.primary.desktopId).run();
    const list = (await (await authedCall(s.mine.session, peersPath(s.executor.desktopId), {}, s.roomEnv)).json()) as { peers: { peerId: string; state: string; claimable: boolean }[] };
    expect(list.peers.find((p) => p.peerId === l.peerId)).toMatchObject({ state: "revoked", claimable: false });
  });
});

describe("POST /api/desktop/peers/:peerId/claim", () => {
  it("exchanges the ticket for a peer token once, and stores only the token's SHA-256", async () => {
    const s = await setup();
    const l = await linked(s);
    const res = await claim(s, s.primary.token, l.peerId, l.ticket);
    expect(res.status).toBe(200);
    const body = (await res.json()) as { peerToken: string; executorDesktopId: string };
    expect(body.executorDesktopId).toBe(s.executor.desktopId);
    expect(body.peerToken.length).toBeGreaterThanOrEqual(40);
    const tokens = await tokensOf(l.peerId);
    expect(tokens).toHaveLength(1);
    expect(tokens[0]).toMatchObject({ token_hash: await sha256Hex(body.peerToken), revoked_at: null });
    expect(JSON.stringify([await row(l.peerId), tokens])).not.toContain(body.peerToken);
    expect(Object.keys(tokens[0] ?? {})).not.toContain("scope");
    expect((await row(l.peerId))?.claim_used_at).not.toBeNull();
    // Once only.
    const again = await claim(s, s.primary.token, l.peerId, l.ticket);
    expect(again.status).toBe(404);
    expect(await tokensOf(l.peerId)).toHaveLength(1);
    const listed = (await (await authedCall(s.mine.session, peersPath(s.executor.desktopId), {}, s.roomEnv)).json()) as { peers: { claimable: boolean }[] };
    expect(listed.peers[0]?.claimable).toBe(false);
  });

  it("lets exactly one of two parallel claims win: one 200, one 404, one token, one audit row", async () => {
    const s = await setup();
    const l = await linked(s);
    const [a, b] = await Promise.all([claim(s, s.primary.token, l.peerId, l.ticket), claim(s, s.primary.token, l.peerId, l.ticket)]);
    expect([a.status, b.status].sort()).toEqual([200, 404]);
    expect(await tokensOf(l.peerId)).toHaveLength(1);
    expect((await auditOf(l.peerId)).filter((e) => e.action === "peer.claim")).toHaveLength(1);
  });

  it("audits peer.claim as the primary desktop with ids only, never the ticket or the token", async () => {
    const s = await setup();
    const l = await linked(s);
    const res = await claim(s, s.primary.token, l.peerId, l.ticket);
    const { peerToken } = (await res.json()) as { peerToken: string };
    const claimed = (await auditOf(l.peerId)).filter((e) => e.action === "peer.claim");
    expect(claimed).toEqual([{ action: "peer.claim", actorKind: "desktop", meta: { peerId: l.peerId, primaryDesktopId: s.primary.desktopId, executorDesktopId: s.executor.desktopId } }]);
    expect(JSON.stringify(claimed)).not.toContain(l.ticket);
    expect(JSON.stringify(claimed)).not.toContain(peerToken);
    // A refused claim writes nothing.
    expect((await claim(s, s.primary.token, l.peerId, "not-the-ticket")).status).toBe(404);
    expect((await auditOf(l.peerId)).filter((e) => e.action === "peer.claim")).toHaveLength(1);
  });

  it("refuses a wrong ticket, another desktop's token, the executor's own token, and a missing or foreign token", async () => {
    const s = await setup();
    const l = await linked(s);
    expect((await claim(s, s.primary.token, l.peerId, "not-the-ticket")).status).toBe(404);
    expect((await claim(s, s.executor.token, l.peerId, l.ticket)).status).toBe(404);
    const third = await pairDesktop(s.mine, { testEnv: s.roomEnv });
    expect((await claim(s, third.token, l.peerId, l.ticket)).status).toBe(404);
    expect((await claim(s, "unknown-token", l.peerId, l.ticket)).status).toBe(401);
    const stranger = await newAccount();
    const theirs = await pairDesktop(stranger);
    expect((await claim(s, theirs.token, l.peerId, l.ticket)).status).toBe(404);
    expect(await tokensOf(l.peerId)).toEqual([]);
    expect((await row(l.peerId))?.claim_used_at).toBeNull();
    // The right caller still can.
    expect((await claim(s, s.primary.token, l.peerId, l.ticket)).status).toBe(200);
  });

  it("works up to 10 minutes after the link and not after, by an injected clock", async () => {
    const s = await setup();
    const early = await linked(s);
    const start = (await row(early.peerId))?.created_at as number;
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime((start + PEER_CLAIM_TTL_SECONDS - 1) * 1000);
    expect((await claim(s, s.primary.token, early.peerId, early.ticket)).status).toBe(200);

    vi.useRealTimers();
    const late = await linked(s);
    const createdAt = (await row(late.peerId))?.created_at as number;
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime((createdAt + PEER_CLAIM_TTL_SECONDS + 2) * 1000);
    expect((await claim(s, s.primary.token, late.peerId, late.ticket)).status).toBe(404);
    expect(await tokensOf(late.peerId)).toEqual([]);
  });

  it("refuses a link that was revoked, and one whose desktops were revoked", async () => {
    const s = await setup();
    const revoked = await linked(s);
    await authedCall(s.mine.session, `${peersPath(s.executor.desktopId)}/${revoked.peerId}`, json({ state: "revoked" }, "PUT"), s.roomEnv);
    expect((await claim(s, s.primary.token, revoked.peerId, revoked.ticket)).status).toBe(404);
    const again = await linked(s);
    await env.DB.prepare("UPDATE desktops SET revoked_at = 5 WHERE id = ?").bind(s.executor.desktopId).run();
    expect((await claim(s, s.primary.token, again.peerId, again.ticket)).status).toBe(404);
  });

  it("is a 400 for a body without a ticket", async () => {
    const s = await setup();
    const l = await linked(s);
    expect((await tokenCall(`/api/desktop/peers/${l.peerId}/claim`, s.primary.token, json({}), s.roomEnv)).status).toBe(400);
  });
});

describe("PUT /api/desktops/:id/peers/:peerId", () => {
  const put = (s: Setup, peerId: string, body: unknown, account: Pick<Account, "session"> = s.mine) => authedCall(account.session, `${peersPath(s.executor.desktopId)}/${peerId}`, json(body, "PUT"), s.roomEnv);

  it("records a requested permission, never writes permission or confirmed, and audits peer.scope", async () => {
    const s = await setup();
    const l = await confirmedLink(s, "read");
    const res = await put(s, l.peerId, { requestedPermission: "control" });
    expect(res.status).toBe(200);
    expect(((await res.json()) as { peer: Record<string, unknown> }).peer).toMatchObject({ state: "confirmed", permission: "read", requestedPermission: "control" });
    expect(await row(l.peerId)).toMatchObject({ permission: "read", requested_permission: "control" });
    const audit = await auditOf(l.peerId);
    expect(audit.at(-1)).toEqual({ action: "peer.scope", actorKind: "user", meta: { peerId: l.peerId, executorDesktopId: s.executor.desktopId, requestedPermission: "control" } });
  });

  it("cannot confirm or set a permission from the web, and an empty body is 400", async () => {
    const s = await setup();
    const l = await linked(s);
    expect((await put(s, l.peerId, { state: "confirmed" })).status).toBe(400);
    expect((await put(s, l.peerId, { permission: "control" })).status).toBe(400);
    expect((await put(s, l.peerId, {})).status).toBe(400);
    expect(await row(l.peerId)).toMatchObject({ state: "pending", permission: null });
  });

  it("revokes with a fresh passkey: row revoked, tokens revoked, the room closes the peer (4003), audit peer.revoke", async () => {
    const s = await setup();
    const l = await confirmedLink(s);
    const stale = await loginAs(s.mine.user.id, { fresh: false });
    const refused = await put(s, l.peerId, { state: "revoked" }, { session: stale });
    expect(refused.status).toBe(403);
    expect(await refused.json()).toMatchObject({ code: "fresh_required" });
    expect(await row(l.peerId)).toMatchObject({ state: "confirmed" });

    s.room.calls.revokes.length = 0;
    const res = await put(s, l.peerId, { state: "revoked" });
    expect(res.status).toBe(200);
    expect(((await res.json()) as { peer: { state: string } }).peer.state).toBe("revoked");
    expect(await row(l.peerId)).toMatchObject({ state: "revoked" });
    expect((await row(l.peerId))?.revoked_at).not.toBeNull();
    expect((await tokensOf(l.peerId)).every((t) => t.revoked_at !== null)).toBe(true);
    expect(s.room.calls.revokes).toEqual([{ desktopId: s.executor.desktopId, target: { deviceId: l.peerId }, code: 4003 }]);
    expect((await auditOf(l.peerId)).at(-1)).toEqual({ action: "peer.revoke", actorKind: "user", meta: { peerId: l.peerId, executorDesktopId: s.executor.desktopId } });
    // Idempotent: the room is told again, and no second audit row is written.
    const auditCount = (await auditOf(l.peerId)).length;
    s.room.calls.revokes.length = 0;
    expect((await put(s, l.peerId, { state: "revoked" })).status).toBe(200);
    expect(s.room.calls.revokes).toHaveLength(1);
    expect((await auditOf(l.peerId)).length).toBe(auditCount);
  });

  it("revokes from the primary's page as well, and refuses a request on a revoked link with 409", async () => {
    const s = await setup();
    const l = await confirmedLink(s);
    const res = await authedCall(s.mine.session, `${peersPath(s.primary.desktopId)}/${l.peerId}`, json({ state: "revoked" }, "PUT"), s.roomEnv);
    expect(res.status).toBe(200);
    expect(s.room.calls.revokes).toContainEqual({ desktopId: s.executor.desktopId, target: { deviceId: l.peerId }, code: 4003 });
    const after = await put(s, l.peerId, { requestedPermission: "control" });
    expect(after.status).toBe(409);
  });

  it("is 404 for another user's link or desktop and for an unknown peer", async () => {
    const s = await setup();
    const l = await linked(s);
    const stranger = await newAccount();
    expect((await put(s, l.peerId, { requestedPermission: "read" }, stranger)).status).toBe(404);
    expect((await put(s, crypto.randomUUID(), { requestedPermission: "read" })).status).toBe(404);
    const third = await pairDesktop(s.mine, { testEnv: s.roomEnv });
    // A link is reached only through one of its own two desktops.
    expect((await authedCall(s.mine.session, `${peersPath(third.desktopId)}/${l.peerId}`, json({ requestedPermission: "read" }, "PUT"), s.roomEnv)).status).toBe(404);
  });
});

describe("GET /api/desktop/peers", () => {
  it("gives the executor its links with the primary's public key, and the primary its own, and a third desktop nothing", async () => {
    const s = await setup();
    const l = await linked(s);
    const read = async (token: string) => (await (await tokenCall("/api/desktop/peers", token, {}, s.roomEnv)).json()) as { peers: Record<string, unknown>[] };
    const primaryKey = (await env.DB.prepare("SELECT public_key, fingerprint FROM desktops WHERE id = ?").bind(s.primary.desktopId).first<{ public_key: string; fingerprint: string }>())!;
    const asExecutor = await read(s.executor.token);
    expect(asExecutor.peers).toHaveLength(1);
    expect(asExecutor.peers[0]).toMatchObject({
      peerId: l.peerId,
      role: "executor",
      primaryDesktopId: s.primary.desktopId,
      primaryPublicKey: primaryKey.public_key,
      primaryFingerprint: primaryKey.fingerprint,
      executorDesktopId: s.executor.desktopId,
      state: "pending",
      permission: null,
      requestedPermission: null,
      claimable: true,
    });
    expect((await read(s.primary.token)).peers[0]).toMatchObject({ peerId: l.peerId, role: "primary" });
    const third = await pairDesktop(s.mine, { testEnv: s.roomEnv });
    expect((await read(third.token)).peers).toEqual([]);
    expect(JSON.stringify(asExecutor)).not.toContain(l.ticket);
  });

  it("needs a token with the grants scope", async () => {
    const s = await setup();
    const relayOnly = `test-relay-only-${crypto.randomUUID()}`;
    await env.DB.prepare("INSERT INTO desktop_tokens (id, desktop_id, token_hash, scope, created_at) VALUES (?, ?, ?, 'relay', 1)").bind(crypto.randomUUID(), s.executor.desktopId, await sha256Hex(relayOnly)).run();
    expect((await tokenCall("/api/desktop/peers", relayOnly, {}, s.roomEnv)).status).toBe(403);
    expect((await tokenCall("/api/desktop/peers", null, {}, s.roomEnv)).status).toBe(401);
  });
});

describe("POST /api/desktop/peers/:peerId/state", () => {
  it("lets only the executor desktop report: the primary and a third desktop get 404", async () => {
    const s = await setup();
    const l = await linked(s);
    const third = await pairDesktop(s.mine, { testEnv: s.roomEnv });
    expect((await report(s, s.primary.token, l.peerId, { state: "confirmed", permission: "control" })).status).toBe(404);
    expect((await report(s, third.token, l.peerId, { state: "confirmed", permission: "control" })).status).toBe(404);
    expect(await row(l.peerId)).toMatchObject({ state: "pending", permission: null });
    expect((await report(s, s.executor.token, l.peerId, { state: "confirmed", permission: "read" })).status).toBe(200);
  });

  it("sets confirmed with a permission, audits peer.confirm, and writes nothing for an unchanged report", async () => {
    const s = await setup();
    const l = await linked(s);
    expect((await report(s, s.executor.token, l.peerId, { state: "confirmed" })).status).toBe(400);
    expect((await report(s, s.executor.token, l.peerId, { state: "confirmed", permission: "read" })).status).toBe(200);
    expect(await row(l.peerId)).toMatchObject({ state: "confirmed", permission: "read" });
    expect((await row(l.peerId))?.confirmed_at).not.toBeNull();
    expect(await auditOf(l.peerId)).toEqual([
      { action: "peer.link", actorKind: "user", meta: expect.any(Object) },
      { action: "peer.confirm", actorKind: "desktop", meta: { peerId: l.peerId, executorDesktopId: s.executor.desktopId, permission: "read" } },
    ]);
    expect((await report(s, s.executor.token, l.peerId, { state: "confirmed", permission: "read" })).status).toBe(200);
    expect((await auditOf(l.peerId)).length).toBe(2);
  });

  it("records a later permission change as peer.scope and fulfils a matching request", async () => {
    const s = await setup();
    const l = await confirmedLink(s, "read");
    await authedCall(s.mine.session, `${peersPath(s.executor.desktopId)}/${l.peerId}`, json({ requestedPermission: "control" }, "PUT"), s.roomEnv);
    expect((await report(s, s.executor.token, l.peerId, { state: "confirmed", permission: "control" })).status).toBe(200);
    expect(await row(l.peerId)).toMatchObject({ permission: "control", requested_permission: null });
    expect((await auditOf(l.peerId)).at(-1)).toEqual({ action: "peer.scope", actorKind: "desktop", meta: { peerId: l.peerId, executorDesktopId: s.executor.desktopId, permission: "control" } });
  });

  it("goes back to pending on request, clearing the permission", async () => {
    const s = await setup();
    const l = await confirmedLink(s, "control");
    expect((await report(s, s.executor.token, l.peerId, { state: "pending" })).status).toBe(200);
    expect(await row(l.peerId)).toMatchObject({ state: "pending", permission: null, confirmed_at: null });
  });

  it("revokes: the row, its tokens and the room (4003), and audits peer.revoke", async () => {
    const s = await setup();
    const l = await confirmedLink(s);
    s.room.calls.revokes.length = 0;
    expect((await report(s, s.executor.token, l.peerId, { state: "revoked" })).status).toBe(200);
    expect(await row(l.peerId)).toMatchObject({ state: "revoked" });
    expect((await tokensOf(l.peerId)).every((t) => t.revoked_at !== null)).toBe(true);
    expect(s.room.calls.revokes).toEqual([{ desktopId: s.executor.desktopId, target: { deviceId: l.peerId }, code: 4003 }]);
    expect((await auditOf(l.peerId)).at(-1)).toEqual({ action: "peer.revoke", actorKind: "desktop", meta: { peerId: l.peerId, executorDesktopId: s.executor.desktopId } });
  });

  it("keeps a server revoked link revoked: confirmed and pending reports get 409, a revoked report is accepted and closes the room again", async () => {
    const s = await setup();
    const l = await confirmedLink(s);
    await authedCall(s.mine.session, `${peersPath(s.executor.desktopId)}/${l.peerId}`, json({ state: "revoked" }, "PUT"), s.roomEnv);
    for (const body of [{ state: "confirmed", permission: "control" }, { state: "pending" }]) {
      const res = await report(s, s.executor.token, l.peerId, body);
      expect(res.status).toBe(409);
      expect(await res.json()).toMatchObject({ code: "conflict" });
    }
    expect(await row(l.peerId)).toMatchObject({ state: "revoked", permission: "read" });
    s.room.calls.revokes.length = 0;
    expect((await report(s, s.executor.token, l.peerId, { state: "revoked" })).status).toBe(200);
    expect(s.room.calls.revokes).toEqual([{ desktopId: s.executor.desktopId, target: { deviceId: l.peerId }, code: 4003 }]);
  });

  it("is 400 for an unknown state and 404 for an unknown peer", async () => {
    const s = await setup();
    const l = await linked(s);
    expect((await report(s, s.executor.token, l.peerId, { state: "linked" })).status).toBe(400);
    expect((await report(s, s.executor.token, crypto.randomUUID(), { state: "pending" })).status).toBe(404);
  });

  it("writes only valid audit meta: ids and enums", async () => {
    const s = await setup();
    const l = await confirmedLink(s, "control");
    await report(s, s.executor.token, l.peerId, { state: "revoked" });
    for (const entry of await auditOf(l.peerId)) {
      for (const value of Object.values(entry.meta)) expect(typeof value).toBe("string");
      expect(JSON.stringify(entry)).not.toContain(l.peerToken);
      expect(JSON.stringify(entry)).not.toContain(l.ticket);
    }
  });
});

describe("what ending a desktop does to its peer links", () => {
  it("DELETE /api/desktop/me of the primary revokes the peer tokens, resets its rows to pending and closes its sockets", async () => {
    const s = await setup();
    const l = await confirmedLink(s, "control");
    s.room.calls.revokes.length = 0;
    expect((await tokenCall("/api/desktop/me", s.primary.token, { method: "DELETE" }, s.roomEnv)).status).toBe(200);
    expect(await row(l.peerId)).toMatchObject({ state: "pending", permission: null, requested_permission: null, confirmed_at: null, claim_hash: null, claim_expires_at: null, claim_used_at: null });
    expect((await tokensOf(l.peerId)).every((t) => t.revoked_at !== null)).toBe(true);
    expect(s.room.calls.revokes).toContainEqual({ desktopId: s.executor.desktopId, target: { deviceId: l.peerId }, code: 4003 });
    // The primary's own room is closed too, as before.
    expect(s.room.calls.revokes).toContainEqual({ desktopId: s.primary.desktopId, target: { all: true }, code: 4003 });
  });

  it("DELETE /api/desktop/me of the executor revokes the peer tokens of links to it", async () => {
    const s = await setup();
    const l = await confirmedLink(s);
    expect((await tokenCall("/api/desktop/me", s.executor.token, { method: "DELETE" }, s.roomEnv)).status).toBe(200);
    expect((await tokensOf(l.peerId)).every((t) => t.revoked_at !== null)).toBe(true);
  });

  it("DELETE /api/desktop/me of the executor voids the unused claim tickets of the links it serves", async () => {
    const s = await setup();
    const l = await linked(s);
    expect(await row(l.peerId)).toMatchObject({ claim_hash: expect.any(String) });
    expect((await tokenCall("/api/desktop/me", s.executor.token, { method: "DELETE" }, s.roomEnv)).status).toBe(200);
    expect(await row(l.peerId)).toMatchObject({ claim_hash: null, claim_expires_at: null });
    expect((await claim(s, s.primary.token, l.peerId, l.ticket)).status).toBe(404);
  });

  it("re-pairing the executor voids the unused claim tickets of the links it serves", async () => {
    const s = await setup();
    const l = await linked(s);
    await pairDesktop(s.mine, { replaces: s.executor.desktopId, testEnv: s.roomEnv });
    expect(await row(l.peerId)).toMatchObject({ claim_hash: null, claim_expires_at: null });
    expect((await claim(s, s.primary.token, l.peerId, l.ticket)).status).toBe(404);
  });

  it("DELETE /api/desktops/:id of the primary revokes tokens and rows and closes the peer sockets", async () => {
    const s = await setup();
    const l = await confirmedLink(s);
    s.room.calls.revokes.length = 0;
    expect((await authedCall(s.mine.session, `/api/desktops/${s.primary.desktopId}`, { method: "DELETE" }, s.roomEnv)).status).toBe(200);
    expect(await row(l.peerId)).toMatchObject({ state: "revoked" });
    expect((await tokensOf(l.peerId)).every((t) => t.revoked_at !== null)).toBe(true);
    expect(s.room.calls.revokes).toContainEqual({ desktopId: s.executor.desktopId, target: { deviceId: l.peerId }, code: 4003 });
  });

  it("DELETE /api/desktops/:id of the executor revokes tokens and rows", async () => {
    const s = await setup();
    const l = await confirmedLink(s);
    expect((await authedCall(s.mine.session, `/api/desktops/${s.executor.desktopId}`, { method: "DELETE" }, s.roomEnv)).status).toBe(200);
    expect(await row(l.peerId)).toMatchObject({ state: "revoked" });
    expect((await tokensOf(l.peerId)).every((t) => t.revoked_at !== null)).toBe(true);
  });

  it("re-pairing the primary revokes its peer tokens and resets its rows to pending; an executor re-pair leaves the rows alone", async () => {
    const s = await setup();
    const l = await confirmedLink(s, "control");
    s.room.calls.revokes.length = 0;
    await pairDesktop(s.mine, { replaces: s.primary.desktopId, testEnv: s.roomEnv });
    expect(await row(l.peerId)).toMatchObject({ state: "pending", permission: null, claim_hash: null });
    expect((await tokensOf(l.peerId)).every((t) => t.revoked_at !== null)).toBe(true);
    expect(s.room.calls.revokes).toContainEqual({ desktopId: s.executor.desktopId, target: { deviceId: l.peerId }, code: 4003 });

    const t = await setup();
    const k = await confirmedLink(t, "control");
    await pairDesktop(t.mine, { replaces: t.executor.desktopId, testEnv: t.roomEnv });
    expect(await row(k.peerId)).toMatchObject({ state: "confirmed", permission: "control" });
  });
});
