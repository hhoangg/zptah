// The "Linked desktops" card of the desktop settings page (multi-desktop Chief): other desktops of the account that may
// read this one, or that this one reads. The web only links (with a fresh passkey), requests nothing the executor has not
// applied and revokes: the executor desktop confirms the link and sets its permission. The claim ticket a new link
// returns is shown once; only its SHA-256 is stored on the server.
import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { QueryBoundary } from "@/features/settings/QueryBoundary";
import { formatRelative } from "@/features/settings/format";
import { useAction } from "@/features/settings/useAction";
import { cn } from "@/lib/utils";
import { Badge } from "@/ui/badge";
import { Button } from "@/ui/button";
import { ConfirmDialog } from "@/ui/ConfirmDialog";
import { Notice } from "@/ui/Notice";
import { SETTINGS_ANCHOR, SETTINGS_DIVIDER_PLAIN, SettingsCard, SettingsRow } from "@/ui/SettingsCard";
import { linkPeer, movePeer, revokePeer, useDesktopPeers, useDesktops, type LinkedPeer, type Peer } from "./api";
import { grantStateLabel, permissionLabel, safeName } from "./format";
import { desktopErrorMessage, Fingerprint } from "./parts";

export function DesktopPeersCard({ desktopId, name }: { desktopId: string; name: string }) {
  const peers = useDesktopPeers(desktopId);
  return (
    <SettingsCard
      id="desktop-linked"
      className={SETTINGS_ANCHOR}
      title="Linked desktops"
      footnote="A linked desktop reads this one through your account. Read only is the default, and you confirm each link on this desktop. Revoking needs your passkey."
    >
      <QueryBoundary query={peers} label="linked desktops">
        {(data) =>
          data.peers.length === 0 ? (
            <p className="px-1.5 py-3 text-small text-muted-text">No other desktop is linked to this one yet.</p>
          ) : (
            <PeerList desktopId={desktopId} name={name} peers={data.peers} />
          )
        }
      </QueryBoundary>
      <AllowAnotherDesktop desktopId={desktopId} name={name} />
    </SettingsCard>
  );
}

function PeerList({ desktopId, name, peers }: { desktopId: string; name: string; peers: Peer[] }) {
  const queryClient = useQueryClient();
  const revoke = useAction(desktopErrorMessage);
  const [target, setTarget] = useState<Peer | null>(null);
  const [moving, setMoving] = useState<Peer | null>(null);
  const [moved, setMoved] = useState<(LinkedPeer & { name: string }) | null>(null);
  const ordered = [...peers].sort((a, b) => Number(a.state === "revoked") - Number(b.state === "revoked") || b.updatedAt - a.updatedAt);

  async function confirmRevoke() {
    if (!target) return;
    const ok = await revoke.run(() => revokePeer(queryClient, desktopId, target.peerId));
    if (ok) setTarget(null);
  }

  const targetName = target ? otherName(target) : "";
  return (
    <>
      <ul className="m-0 list-none p-0">
        {ordered.map((peer) => (
          <PeerRow
            key={peer.peerId}
            peer={peer}
            onRevoke={() => {
              revoke.reset();
              setTarget(peer);
            }}
            onMove={() => setMoving(peer)}
          />
        ))}
      </ul>
      {moved ? <ClaimTicketNotice linked={moved} onHide={() => setMoved(null)} /> : null}
      {moving ? (
        <MovePeerDialog
          desktopId={desktopId}
          name={name}
          peer={moving}
          peers={peers}
          onClose={() => setMoving(null)}
          onMoved={(linked) => {
            setMoved(linked);
            setMoving(null);
          }}
        />
      ) : null}
      <ConfirmDialog
        open={target !== null}
        onOpenChange={(open) => {
          if (!open) setTarget(null);
        }}
        title={`Revoke the link with ${targetName}?`}
        description={`${targetName} will no longer be able to read ${name}, and its connection closes at once. Linking it again needs a new confirmation on the desktop.`}
        confirmLabel="Revoke link"
        destructive
        busy={revoke.busy}
        error={revoke.error}
        notice={revoke.notice}
        onConfirm={() => void confirmRevoke()}
      />
    </>
  );
}

/** The desktop on the other end of the link, as text. */
function otherName(peer: Peer): string {
  return safeName(peer.role === "executor" ? peer.primaryName : peer.executorName, "Unnamed desktop");
}

function PeerRow({ peer, onRevoke, onMove }: { peer: Peer; onRevoke: () => void; onMove: () => void }) {
  const name = otherName(peer);
  const revoked = peer.state === "revoked";
  // This desktop is the executor when it is read; otherwise it is the primary that reads another one.
  const reads = peer.role === "executor";
  return (
    <li className={cn("relative flex flex-wrap items-center gap-x-3 gap-y-2 rounded-row px-1.5 py-2", SETTINGS_DIVIDER_PLAIN)}>
      <div className="min-w-0 flex-[1_1_14rem] wrap-anywhere">
        <span className="flex flex-wrap items-center gap-x-2 gap-y-1 text-row text-content">
          <span className="min-w-0 wrap-anywhere">{name}</span>
          <span className="inline-flex flex-wrap items-center gap-1.5">
            <Badge variant={revoked ? "destructive" : peer.state === "pending" ? "outline" : "default"}>{grantStateLabel(peer.state)}</Badge>
          </span>
        </span>
        {reads ? <Fingerprint hex={peer.primaryFingerprint} className="block" /> : null}
        <span className="block text-meta text-muted-text">{reads ? "Reads this desktop" : "This desktop reads it"}</span>
        {revoked ? null : (
          <span className="block text-meta text-muted-text">
            {peer.state === "pending"
              ? peer.claimable
                ? `Waiting for ${name} to claim the link, then for confirmation on ${reads ? "this desktop" : "the other desktop"}`
                : `Waiting for confirmation on ${reads ? "this desktop" : "the other desktop"}`
              : `Permission: ${permissionLabel(peer.permission)}`}
            {peer.confirmedAt !== null ? `, confirmed ${formatRelative(peer.confirmedAt)}` : ""}
          </span>
        )}
      </div>
      {revoked || !reads ? null : (
        <Button type="button" variant="outline" size="sm" aria-label={`Move the link with ${name} to another desktop`} onClick={onMove}>
          Move
        </Button>
      )}
      {revoked ? null : (
        <Button type="button" variant="outline" size="sm" className="text-deletions" aria-label={`Revoke the link with ${name}`} onClick={onRevoke}>
          Revoke
        </Button>
      )}
    </li>
  );
}

/** The other live desktops of the account that are not already linked to this one (a revoked link may be made again). */
function AllowAnotherDesktop({ desktopId, name }: { desktopId: string; name: string }) {
  const queryClient = useQueryClient();
  const desktops = useDesktops();
  const peers = useDesktopPeers(desktopId);
  const link = useAction(desktopErrorMessage);
  const [open, setOpen] = useState(false);
  const [choice, setChoice] = useState("");
  const [linked, setLinked] = useState<(LinkedPeer & { name: string }) | null>(null);

  const taken = new Set((peers.data?.peers ?? []).filter((peer) => peer.state !== "revoked" && peer.role === "executor").map((peer) => peer.primaryDesktopId));
  const candidates = (desktops.data?.desktops ?? []).filter((item) => item.id !== desktopId && !taken.has(item.id));
  const selected = candidates.some((item) => item.id === choice) ? choice : (candidates[0]?.id ?? "");

  async function confirm() {
    const primary = candidates.find((item) => item.id === selected);
    if (!primary) return;
    let result: LinkedPeer | null = null;
    const ok = await link.run(async () => {
      result = await linkPeer(queryClient, desktopId, primary.id);
    });
    if (ok && result) {
      setLinked({ ...(result as LinkedPeer), name: safeName(primary.name, "Unnamed desktop") });
      setOpen(false);
    }
  }

  return (
    <>
      <SettingsRow
        icon="computer"
        title="Allow another desktop to read this one"
        description={candidates.length === 0 && desktops.data ? "Pair another desktop to your account first" : "Needs your passkey"}
        onClick={() => {
          link.reset();
          setOpen(true);
        }}
        disabled={candidates.length === 0}
      />
      {linked ? <ClaimTicketNotice linked={linked} onHide={() => setLinked(null)} /> : null}
      <ConfirmDialog
        open={open}
        onOpenChange={setOpen}
        title="Allow another desktop to read this one?"
        description={
          <>
            <span className="block">
              The desktop you choose can read the status of {name} through your account. It starts as read only, and you confirm it on {name}. You can revoke it at any
              time.
            </span>
            <label className="mt-3 flex flex-col gap-1 text-meta text-muted-text">
              Desktop that may read {name}
              <select
                aria-label="Desktop that may read this one"
                value={selected}
                disabled={link.busy}
                onChange={(event) => setChoice(event.target.value)}
                className="h-9 rounded-[12px] border border-stroke bg-transparent px-2 text-body text-content"
              >
                {candidates.map((item) => (
                  <option key={item.id} value={item.id}>
                    {safeName(item.name, "Unnamed desktop")}
                  </option>
                ))}
              </select>
            </label>
          </>
        }
        confirmLabel="Allow"
        confirmDisabled={selected === ""}
        busy={link.busy}
        error={link.error}
        notice={link.notice}
        onConfirm={() => void confirm()}
      />
    </>
  );
}

/** The one-time claim ticket of a new link (or a move). It works once and expires in 10 minutes; it is never stored. */
function ClaimTicketNotice({ linked, onHide }: { linked: LinkedPeer & { name: string }; onHide: () => void }) {
  return (
    <Notice variant="info" title={`Link created for ${linked.name}`} className="mx-1.5 my-2">
      <span className="block">Claim ticket, shown once. It works once and expires in 10 minutes.</span>
      <code data-testid="peer-claim-ticket" className="mt-1 block font-mono text-meta break-all select-all">
        {linked.claim.ticket}
      </code>
      <Button type="button" variant="ghost" size="sm" className="mt-1" onClick={onHide}>
        Hide the ticket
      </Button>
    </Notice>
  );
}

/** Moves this executor's link to another desktop: the old link is revoked at once, the new one starts over (fresh passkey). */
function MovePeerDialog({
  desktopId,
  name,
  peer,
  peers,
  onClose,
  onMoved,
}: {
  desktopId: string;
  name: string;
  peer: Peer;
  peers: Peer[];
  onClose: () => void;
  onMoved: (linked: LinkedPeer & { name: string }) => void;
}) {
  const queryClient = useQueryClient();
  const desktops = useDesktops();
  const move = useAction(desktopErrorMessage);
  const [choice, setChoice] = useState("");
  const current = otherName(peer);

  const taken = new Set(peers.filter((item) => item.state !== "revoked" && item.role === "executor").map((item) => item.primaryDesktopId));
  const candidates = (desktops.data?.desktops ?? []).filter((item) => item.id !== desktopId && item.id !== peer.primaryDesktopId && !taken.has(item.id));
  const selected = candidates.some((item) => item.id === choice) ? choice : (candidates[0]?.id ?? "");

  async function confirm() {
    const primary = candidates.find((item) => item.id === selected);
    if (!primary) return;
    let result: LinkedPeer | null = null;
    const ok = await move.run(async () => {
      result = await movePeer(queryClient, desktopId, peer.peerId, primary.id);
    });
    if (ok && result) onMoved({ ...(result as LinkedPeer), name: safeName(primary.name, "Unnamed desktop") });
  }

  return (
    <ConfirmDialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Move the link to another desktop?"
      description={
        <>
          <span className="block">
            {current} is revoked at once and its connection closes. The desktop you choose starts as read only and must be confirmed again on {name}, with its own
            permission and selection: nothing is carried over. Moving back to a desktop you revoked on {name} itself needs "Allow again" there. Needs your passkey.
          </span>
          <label className="mt-3 flex flex-col gap-1 text-meta text-muted-text">
            New desktop that may read {name}
            <select
              aria-label="New desktop that may read this one"
              value={selected}
              disabled={move.busy}
              onChange={(event) => setChoice(event.target.value)}
              className="h-9 rounded-[12px] border border-stroke bg-transparent px-2 text-body text-content"
            >
              {candidates.map((item) => (
                <option key={item.id} value={item.id}>
                  {safeName(item.name, "Unnamed desktop")}
                </option>
              ))}
            </select>
          </label>
          {desktops.data && candidates.length === 0 ? <span className="mt-2 block text-meta text-muted-text">No other desktop is available to move this link to.</span> : null}
        </>
      }
      confirmLabel="Move link"
      confirmDisabled={selected === ""}
      busy={move.busy}
      error={move.error}
      notice={move.notice}
      onConfirm={() => void confirm()}
    />
  );
}
