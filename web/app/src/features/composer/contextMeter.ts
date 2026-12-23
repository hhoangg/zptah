// The context meter of a session (the desktop's meter next to Send, ported): how much of the conversation is used against
// the size where the harness compacts it. Claude Code compacts near 400K tokens on a 1M model, so the meter measures
// against that point (`contextThreshold`) and shows the model's whole window (`contextWindow`) as the end of the bar.
// A session the desktop has not opened, or whose harness has not reported its window, has no meter at all.
import { CHIEF_CONVERSATION_ID, type CompactWindow, type SessionCard } from "@monoptah/protocol";

/** Below this share of the compact point the meter says there is plenty of room. */
export const ROOMY_BELOW = 0.6;
/** Above this share of the compact point the meter turns amber. */
export const WARN_ABOVE = 0.8;

export type MeterLevel = "roomy" | "steady" | "warn";

export interface ContextMeterModel {
  used: number;
  /** Tokens at which the harness compacts. Equals `max` when it only compacts at the window. */
  threshold: number;
  /** The model's whole window. */
  max: number;
  /** Use against the compact point, 0 to 1. */
  ratio: number;
  /** Rounded `ratio`, as a percentage. */
  percent: number;
  /** How far the bar is filled, against the whole window, 0 to 1. */
  fill: number;
  /** Where the compact point sits on the bar, 0 to 1. `null` when it is the end of the bar. */
  tick: number | null;
  level: MeterLevel;
  /** "351K / 400K before compact · max 1M", or "351K / 200K tokens" when there is no earlier compact point. */
  detail: string;
  /** A sentence under the bar, or `null` between the two bounds. */
  hint: string | null;
  /** The compact window that applies (Claude Code only). `null` when the harness takes no choice. */
  window: CompactWindow | null;
  /** The session's own pick, `null` when it made none. */
  own: CompactWindow | null;
}

/** The desktop's `format_tokens`: 351000 is "351K", 1500000 is "1.5M", 9500 is "9.5K". */
export function formatTokens(count: number): string {
  let value: number;
  let suffix: string;
  if (count >= 1_000_000) {
    value = count / 1_000_000;
    suffix = "M";
  } else if (count >= 1000) {
    value = count / 1000;
    suffix = "K";
  } else {
    return String(Math.max(0, Math.round(count)));
  }
  if (value < 10) return `${value.toFixed(1).replace(/0+$/, "").replace(/\.$/, "")}${suffix}`;
  return `${value.toFixed(0)}${suffix}`;
}

export type MeterFields = Pick<SessionCard, "contextUsed" | "contextWindow" | "contextThreshold" | "compactWindow" | "compactWindowOverride">;

/** The meter of a session card, or `null` while there is nothing to measure. */
export function contextMeter(card: MeterFields | undefined): ContextMeterModel | null {
  if (!card || card.contextUsed === undefined || card.contextWindow === undefined || !(card.contextWindow > 0)) return null;
  const max = card.contextWindow;
  const threshold = Math.min(card.contextThreshold !== undefined && card.contextThreshold > 0 ? card.contextThreshold : max, max);
  const used = Math.max(0, card.contextUsed);
  const ratio = Math.min(used / threshold, 1);
  const tick = threshold < max ? threshold / max : null;
  const level: MeterLevel = ratio < ROOMY_BELOW ? "roomy" : ratio > WARN_ABOVE ? "warn" : "steady";
  const detail = tick !== null ? `${formatTokens(used)} / ${formatTokens(threshold)} before compact · max ${formatTokens(max)}` : `${formatTokens(used)} / ${formatTokens(max)} tokens`;
  const hint = level === "roomy" ? "You have plenty of room." : level === "warn" ? "Close to the point where this conversation is compacted. Compact it now, or start a new session with a summary." : null;
  return {
    used,
    threshold,
    max,
    ratio,
    percent: Math.round(ratio * 100),
    fill: Math.min(used / max, 1),
    tick,
    level,
    detail,
    hint,
    window: card.compactWindow ?? null,
    own: card.compactWindowOverride ?? null,
  };
}

/** Why "Compact now" cannot run, or `null` when it can. The desktop's own reason wins over the generic ones. */
export function compactBlockedReason(state: { readOnly: boolean; offline: boolean; busy: boolean; supported: boolean; row: { available: boolean; reason?: string | undefined } | undefined }): string | null {
  if (state.readOnly) return "Ask for control to compact this session.";
  if (state.offline) return "Reconnect to the desktop to compact.";
  if (state.busy) return "Wait for the current turn to finish.";
  if (!state.supported) return "This desktop cannot compact from the web.";
  if (!state.row) return "Checking whether this session can be compacted…";
  return state.row.available ? null : (state.row.reason ?? "Compacting is not available now.");
}

/**
 * A Mono's chat (the Chief too) carries its soul, memory and checkpoint, so "New session with summary" is not offered:
 * the new session would be a plain one. The card names the Mono of its own sessions; the Mono and Chief chats have
 * their own conversation ids.
 */
export function isMonoConversation(sessionId: string, card: { monoId?: string } | undefined): boolean {
  return Boolean(card?.monoId) || sessionId === CHIEF_CONVERSATION_ID || sessionId.startsWith("mono:");
}
