// Shared guard for the cheap read calls the web sends to the desktop, which has a small global pending budget
// (an overflow answers `busy`). It sits in `LinkConnection.request`, so every screen benefits:
// - identical in-flight reads (same method and params) share one request;
// - stable answers (models, commands, emoji, profile) are cached for a TTL, and dropped on reconnect and after a
//   write of the same family;
// - at most `maxConcurrent` guarded reads are on the wire (the per-Mono fan-out waits its turn);
// - after a `busy` answer, guarded reads fail locally with the same `busy` until `retryAfter` has passed.
import { LinkRequestError, type RequestOptions } from "./session.ts";

type Send = (method: string, params: unknown, options: RequestOptions) => Promise<unknown>;

/** Read methods that are deduped, limited and backed off. Value: cache TTL in ms (0 = no cache). */
export const GUARDED_READS: Readonly<Record<string, number>> = {
  "models.list": 60_000,
  "commands.list": 30_000,
  "mono.emoji": 24 * 60 * 60_000,
  // Not cached: the Refresh button and the reset dialog re-read it on purpose. Dedupe and the limit still apply.
  "mono.profile": 0,
  "mono.browserApprovals": 0,
};

/** A write whose method starts with `writes` drops the cached reads whose method starts with any of `drops`. */
const INVALIDATED_BY: ReadonlyArray<{ writes: string; drops: readonly string[] }> = [
  { writes: "models.", drops: ["models."] },
  { writes: "commands.", drops: ["commands."] },
  { writes: "mono.", drops: ["mono.profile", "mono.browserApprovals"] },
  // Only writes that can change a picture drop the emoji (answering an approval does not).
  { writes: "mono.update", drops: ["mono.emoji"] },
  { writes: "mono.reset", drops: ["mono.emoji"] },
  { writes: "mono.create", drops: ["mono.emoji"] },
  { writes: "conversation.", drops: ["models.", "commands."] },
  { writes: "session.", drops: ["models.", "commands."] },
  { writes: "project.", drops: ["models.", "commands."] },
  { writes: "cloud.", drops: ["models.", "commands."] },
  { writes: "accounts.", drops: ["models."] },
];

export const MAX_CONCURRENT_GUARDED_READS = 2;
/** Cooldown after a `busy` without `retryAfter`. */
export const DEFAULT_BUSY_COOLDOWN_MS = 2_000;
export const MAX_BUSY_COOLDOWN_MS = 10_000;

export interface RequestGuardOptions {
  now?: () => number;
  maxConcurrent?: number;
}

interface Shared {
  promise: Promise<unknown>;
  /** Callers still waiting for this read. */
  refs: number;
  /** Set while the read waits for a slot: drops it from the queue. */
  cancelQueued: (() => void) | null;
}

export class RequestGuard {
  readonly #send: Send;
  readonly #now: () => number;
  readonly #max: number;
  readonly #inflight = new Map<string, Shared>();
  readonly #cache = new Map<string, { value: unknown; expires: number }>();
  readonly #queue: Array<() => void> = [];
  #active = 0;
  /** Per method: a `busy` on one read method does not block the others. */
  readonly #busy = new Map<string, { until: number; error: LinkRequestError }>();
  /** Bumped by `clear()`: a read that started before it must not fill the cache. */
  #epoch = 0;

  constructor(send: Send, options: RequestGuardOptions = {}) {
    this.#send = send;
    this.#now = options.now ?? Date.now;
    this.#max = options.maxConcurrent ?? MAX_CONCURRENT_GUARDED_READS;
  }

  /** Drops every cached answer (reconnect, revoke). In-flight reads finish but are not cached. */
  clear(): void {
    this.#epoch += 1;
    this.#cache.clear();
    this.#inflight.clear();
    this.#busy.clear();
  }

  request(method: string, params: unknown, options: RequestOptions): Promise<unknown> {
    const ttl = GUARDED_READS[method];
    if (ttl === undefined) return this.#write(method, params, options);
    const key = `${method}\u0000${stableStringify(params)}`;
    // `fresh`: a refetch or invalidate of a query that already has data must see the desktop, not the cache.
    const cached = options.fresh ? undefined : this.#cache.get(key);
    if (cached) {
      if (cached.expires > this.#now()) return Promise.resolve(cached.value);
      this.#cache.delete(key);
    }
    let shared = this.#inflight.get(key);
    if (!shared) {
      const cooling = this.#cooldown(method);
      if (cooling) return Promise.reject(cooling);
      const created: Shared = { promise: Promise.resolve(), refs: 0, cancelQueued: null };
      created.promise = this.#run(key, method, params, ttl, created);
      shared = created;
      this.#inflight.set(key, created);
    }
    shared.refs += 1;
    const entry = shared;
    return withAbort(entry.promise, options.signal, () => {
      entry.refs -= 1;
      if (entry.refs === 0) entry.cancelQueued?.();
    });
  }

  #cooldown(method: string): LinkRequestError | null {
    const busy = this.#busy.get(method);
    if (!busy) return null;
    const left = busy.until - this.#now();
    if (left <= 0) {
      this.#busy.delete(method);
      return null;
    }
    return new LinkRequestError(busy.error.message, "busy", Math.max(1, Math.ceil(left / 1000)));
  }

  async #write(method: string, params: unknown, options: RequestOptions): Promise<unknown> {
    const result = await this.#send(method, params, options);
    for (const rule of INVALIDATED_BY) {
      if (!method.startsWith(rule.writes)) continue;
      for (const key of [...this.#cache.keys()]) {
        if (rule.drops.some((prefix) => key.startsWith(prefix))) this.#cache.delete(key);
      }
    }
    return result;
  }

  async #run(key: string, method: string, params: unknown, ttl: number, shared: Shared): Promise<unknown> {
    const epoch = this.#epoch;
    try {
      await this.#acquire(shared);
    } catch (error) {
      this.#drop(key, epoch, shared);
      throw error;
    }
    try {
      // The cooldown may have started while this read waited in the queue.
      const cooling = this.#cooldown(method);
      if (cooling) throw cooling;
      const value = await this.#send(method, params, {});
      if (ttl > 0 && epoch === this.#epoch) this.#cache.set(key, { value, expires: this.#now() + ttl });
      return value;
    } catch (error) {
      if (error instanceof LinkRequestError && error.code === "busy" && epoch === this.#epoch && !this.#busy.has(method)) {
        const ms = Math.min(MAX_BUSY_COOLDOWN_MS, error.retryAfter !== undefined ? error.retryAfter * 1000 : DEFAULT_BUSY_COOLDOWN_MS);
        this.#busy.set(method, { until: this.#now() + ms, error });
      }
      throw error;
    } finally {
      this.#release();
      this.#drop(key, epoch, shared);
    }
  }

  #drop(key: string, epoch: number, shared: Shared): void {
    if (epoch === this.#epoch && this.#inflight.get(key) === shared) this.#inflight.delete(key);
  }

  #acquire(shared: Shared): Promise<void> {
    if (this.#active < this.#max) {
      this.#active += 1;
      return Promise.resolve();
    }
    return new Promise((resolve, reject) => {
      const slot = (): void => {
        shared.cancelQueued = null;
        resolve();
      };
      shared.cancelQueued = () => {
        const at = this.#queue.indexOf(slot);
        if (at === -1) return;
        this.#queue.splice(at, 1);
        shared.cancelQueued = null;
        reject(new LinkRequestError("The request was aborted", "aborted"));
      };
      this.#queue.push(slot);
    });
  }

  #release(): void {
    const next = this.#queue.shift();
    if (next) next();
    else this.#active -= 1;
  }
}

function withAbort<T>(promise: Promise<T>, signal: AbortSignal | undefined, onAborted: () => void): Promise<T> {
  if (!signal) return promise;
  return new Promise<T>((resolve, reject) => {
    const onAbort = (): void => {
      onAborted();
      reject(new LinkRequestError("The request was aborted", "aborted"));
    };
    if (signal.aborted) return onAbort();
    signal.addEventListener("abort", onAbort, { once: true });
    promise.then(
      (value) => {
        signal.removeEventListener("abort", onAbort);
        resolve(value);
      },
      (error: unknown) => {
        signal.removeEventListener("abort", onAbort);
        reject(error);
      },
    );
  });
}

function stableStringify(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(stableStringify).join(",")}]`;
  if (value && typeof value === "object") {
    const entries = Object.entries(value as Record<string, unknown>)
      .filter(([, v]) => v !== undefined)
      .sort(([a], [b]) => (a < b ? -1 : 1));
    return `{${entries.map(([k, v]) => `${JSON.stringify(k)}:${stableStringify(v)}`).join(",")}}`;
  }
  return JSON.stringify(value) ?? "null";
}
