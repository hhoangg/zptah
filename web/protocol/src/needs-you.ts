import "./zod-config.ts";
import { z } from "zod";

/** Why a Mono's `status` is "needs-you": `reason` is "question", "approval", "browser" or "usageLimit", the last with the
 * reset time (milliseconds, null when unknown) and whether the chat goes on by itself then. Absent with any other status
 * and from an older desktop. */
export const MonoNeedsYouSchema = z.looseObject({ reason: z.string(), resetsAt: z.number().nullable().optional(), resumeAtReset: z.boolean().optional() });
export type MonoNeedsYou = z.infer<typeof MonoNeedsYouSchema>;
