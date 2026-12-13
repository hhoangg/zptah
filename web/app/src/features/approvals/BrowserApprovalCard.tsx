// A Mono's browser approval card in its chat (`mono.browserApprovals`), so the user can answer while away from the
// computer. The card model, its choices and the money rule are the desktop's (mono/browser/trust/remote.rs):
// this only shows the card and sends one of its own answers (`mono.answerBrowserApproval`).
//
// Security: every text comes from what a web page said and is rendered as plain React text only. A card about money
// (`answerable: false`) shows only Deny and says it is approved on the computer; the desktop refuses an allow anyway.
// Nothing but an explicit `control` link with the desktop's remote approvals on enables the buttons. A new card arms
// its buttons only after ARM_DELAY_MS, and one card is answered once.
import { useEffect, useRef, useState } from "react";
import type { BrowserApproval } from "@monoptah/protocol";
import { useLinkMutation, useLinkQuery } from "@/data";
import { useLinkState } from "@/link";
import { Button } from "@/ui/button";
import { Glass } from "@/ui/Glass";
import { Shield } from "@/ui/icons";
import { cn } from "@/lib/utils";
import { APPROVAL_CONNECTING_REASON, APPROVAL_LINK_NOT_READY_REASON, APPROVAL_READ_ONLY_REASON, ARM_DELAY_MS } from "./ApprovalCard";

export const BROWSER_APPROVAL_POLL_MS = 3000;
export const BROWSER_APPROVAL_MAX_BACKOFF_MS = 30_000;

/**
 * Delay before the next poll. TanStack evaluates it after a fetch settles and never cancels a fetch in flight, and the read guard shares identical in-flight reads, so polls do not pile up. After an error the
 * delay doubles per consecutive failure (a `busy` with `retryAfter` waits at least that long), up to 30 s.
 */
export function browserApprovalPollMs(error: unknown, failures: number): number {
  if (!error) return BROWSER_APPROVAL_POLL_MS;
  const asked = (error as { retryAfter?: unknown }).retryAfter;
  const floor = typeof asked === "number" && asked > 0 ? asked * 1000 : 0;
  const backoff = BROWSER_APPROVAL_POLL_MS * 2 ** Math.min(Math.max(failures, 1), 4);
  return Math.min(BROWSER_APPROVAL_MAX_BACKOFF_MS, Math.max(floor, backoff));
}
interface PollState {
  /** `queryHash` the counts below belong to. */
  hash: string;
  dataUpdates: number;
  errorUpdates: number;
  failures: number;
}

/**
 * The `refetchInterval` of the approval poll. It counts the consecutive failed polls itself: TanStack resets
 * `fetchFailureCount` at the start of every fetch, so with `retry: false` it is never above 1 and the backoff would stall at
 * 6 s. A success resets the count. The count follows the query's own update counters, so it does not matter how often
 * TanStack asks for the interval.
 */
export function createBrowserApprovalInterval(): (query: {
  queryHash: string;
  state: { status: string; error: unknown; dataUpdateCount: number; errorUpdateCount: number };
}) => number {
  const seen: PollState = { hash: "", dataUpdates: 0, errorUpdates: 0, failures: 0 };
  return ({ queryHash, state }) => {
    if (seen.hash !== queryHash) Object.assign(seen, { hash: queryHash, dataUpdates: state.dataUpdateCount, errorUpdates: state.errorUpdateCount, failures: state.status === "error" ? 1 : 0 });
    if (state.dataUpdateCount !== seen.dataUpdates) {
      // A poll succeeded since the last look: the run of failures is over.
      seen.dataUpdates = state.dataUpdateCount;
      seen.errorUpdates = state.errorUpdateCount;
      seen.failures = 0;
    } else if (state.errorUpdateCount !== seen.errorUpdates) {
      seen.failures += state.errorUpdateCount - seen.errorUpdates;
      seen.errorUpdates = state.errorUpdateCount;
    }
    return browserApprovalPollMs(state.status === "error" ? state.error : null, seen.failures);
  };
}
export const BROWSER_APPROVALS_OFF_REASON = "Answering from here is off. Turn on remote approvals in zptah on your computer, or answer there.";
export const BROWSER_APPROVAL_FAILED = "Could not send the answer. The card stays open on the computer.";
const MAX_LINE_CHARS = 400;

export type BrowserDecision = "allowOnce" | "allowConversation" | "deny";

const clip = (text: string) => (text.length > MAX_LINE_CHARS ? `${text.slice(0, MAX_LINE_CHARS - 1)}…` : text);

export interface BrowserApprovalCardViewProps {
  cards: readonly BrowserApproval[];
  onAnswer: (card: BrowserApproval, decision: BrowserDecision) => Promise<void>;
  /** When set no button is enabled and this text explains why. */
  disabledReason?: string;
  className?: string;
}

/** The oldest open card, with the answers it offers. */
export function BrowserApprovalCardView({ cards, onAnswer, disabledReason, className }: BrowserApprovalCardViewProps) {
  const card = cards[0];
  const id = card?.id ?? null;
  const [armedFor, setArmedFor] = useState<string | null>(null);
  // The card an answer failed for: the message shows only while that card is current.
  const [errorFor, setErrorFor] = useState<string | null>(null);
  const [answered, setAnswered] = useState<ReadonlySet<string>>(() => new Set());
  // Synchronous lock: two clicks in one tick send once.
  const locked = useRef(new Set<string>());

  useEffect(() => {
    if (id === null) return;
    const timer = setTimeout(() => setArmedFor(id), ARM_DELAY_MS);
    return () => {
      clearTimeout(timer);
      setArmedFor(null);
    };
  }, [id]);

  if (!card) return null;
  const busy = disabledReason != null || armedFor !== card.id || answered.has(card.id);
  const error = errorFor === card.id ? BROWSER_APPROVAL_FAILED : null;
  const decide = async (decision: BrowserDecision) => {
    if (busy || locked.current.has(card.id)) return;
    locked.current.add(card.id);
    setAnswered((previous) => new Set(previous).add(card.id));
    try {
      await onAnswer(card, decision);
    } catch {
      setErrorFor(card.id);
    }
  };

  return (
    <section aria-label="Browser approval" data-testid="browser-approval" className={cn("px-4 pb-2", className)}>
      <Glass className="flex flex-col gap-2 rounded-xl p-3">
        <div className="flex items-start gap-2">
          <Shield aria-hidden className="mt-0.5 size-4 shrink-0 text-caution" />
          <p className="text-body font-medium" style={{ unicodeBidi: "isolate" }}>
            {clip(card.headline)}
          </p>
        </div>
        {card.lines.map((line, index) => (
          <p key={index} className="text-meta text-muted-text" style={{ unicodeBidi: "isolate" }}>
            {clip(line)}
          </p>
        ))}
        {card.purpose ? (
          <p className="text-meta text-muted-text" style={{ unicodeBidi: "isolate" }}>
            {clip(card.purpose)}
          </p>
        ) : null}
        {!card.answerable && card.readOnlyReason ? (
          <p className="text-meta text-caution" data-testid="browser-approval-on-computer">
            {card.readOnlyReason} Approve it on the computer; you can still deny it here.
          </p>
        ) : null}
        {disabledReason ? <p className="text-meta text-muted-text">{disabledReason}</p> : null}
        {error ? (
          <p role="alert" className="text-meta text-deletions">
            {error}
          </p>
        ) : null}
        {cards.length > 1 ? <p className="text-meta text-muted-text">{cards.length - 1} more waiting.</p> : null}
        <div className="mt-1 flex flex-wrap items-center justify-end gap-2">
          <Button type="button" variant="outline" size="pill" disabled={busy} onClick={() => void decide("deny")}>
            {card.deny}
          </Button>
          {card.answerable && card.allowConversation ? (
            <Button type="button" variant="outline" size="pill" disabled={busy} onClick={() => void decide("allowConversation")}>
              {card.allowConversation}
            </Button>
          ) : null}
          {card.answerable ? (
            <Button type="button" size="pill" disabled={busy} onClick={() => void decide("allowOnce")}>
              {card.allowOnce}
            </Button>
          ) : null}
        </div>
      </Glass>
    </section>
  );
}

/** Feeds the card from the desktop. Renders nothing when no card is open or the desktop does not know the method. */
export function BrowserApprovalCard({ monoId, className }: { monoId: string; className?: string }) {
  const permission = useLinkState((state) => state.permission);
  const status = useLinkState((state) => state.status);
  const [interval] = useState(createBrowserApprovalInterval);
  const query = useLinkQuery("mono.browserApprovals", { monoId }, { refetchInterval: interval, retry: false, staleTime: 0 });
  const answer = useLinkMutation("mono.answerBrowserApproval");
  const cards = query.data?.cards ?? [];
  if (cards.length === 0) return null;
  const reason =
    permission !== "control"
      ? permission === null
        ? APPROVAL_CONNECTING_REASON
        : APPROVAL_READ_ONLY_REASON
      : status !== "ready"
        ? APPROVAL_LINK_NOT_READY_REASON
        : query.data?.remoteApprovals
          ? undefined
          : BROWSER_APPROVALS_OFF_REASON;
  return (
    <BrowserApprovalCardView
      cards={cards}
      {...(reason ? { disabledReason: reason } : {})}
      {...(className ? { className } : {})}
      onAnswer={async (card, decision) => {
        await answer.mutateAsync({ monoId, approvalId: card.id, decision });
        await query.refetch();
      }}
    />
  );
}
