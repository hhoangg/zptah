// What a Mono's "needs-you" status is about, from `needsYou` of the desktop. A usage limit asks for no input, and one that
// goes on by itself at the reset asks for nothing at all. An older desktop sends no reason: "Needs you".
import type { MonoNeedsYou } from "@monoptah/protocol";

export interface MonoAttention {
  /** What the row says instead of the last message. */
  line: string;
  /** Whether a person has to do something. */
  needsUser: boolean;
}

/** "Out of usage until 21:02", with the day when the reset is not today. */
export function outOfUsage(resetsAt: number | null | undefined, now = Date.now()): string {
  if (!resetsAt || resetsAt <= now) return "Out of usage";
  const date = new Date(resetsAt);
  const time = date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const day = date.toDateString() === new Date(now).toDateString() ? "" : `${date.toLocaleDateString([], { weekday: "short" })} `;
  return `Out of usage until ${day}${time}`;
}

export function monoAttention(mono: { status?: string | undefined; needsYou?: MonoNeedsYou | undefined }, now = Date.now()): MonoAttention | null {
  if (mono.status !== "needs-you") return null;
  if (mono.needsYou?.reason !== "usageLimit") return { line: "Needs you", needsUser: true };
  return { line: outOfUsage(mono.needsYou.resetsAt, now), needsUser: mono.needsYou.resumeAtReset !== true };
}
