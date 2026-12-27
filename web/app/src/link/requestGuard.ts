// Shared guard for the cheap read calls the web sends to the desktop, which has a small global pending budget
// (an overflow answers `busy`). It sits in `LinkConnection.request`, so every screen benefits:
// - identical in-flight reads (same method and params) share one request;
// - stable answers (models, commands, emoji, profile) are cached for a TTL, and dropped on reconnect and after a
//   write of the same family;
// - at most `maxConcurrent` guarded reads are on the wire (the per-Mono fan-out waits its turn);
// - after a `busy` answer, guarded reads fail locally with the same `busy` until `retryAfter` has passed
//   (a `fresh` read, the user's own Refresh, is sent anyway).
// Only real writes (a method whose class in the protocol table is not `read`) invalidate; a read the guard does not
// cover (conversation.read, project.files, ...) never clears a cache.
import { METHODS } from "@monoptah/protocol";
import { LinkRequestError, type RequestOptions } from "./session.ts";

type Send = (method: string, params: unknown, options: RequestOptions) => Promise<unknown>;

/** Read methods that are deduped, limited and backed off. Value: cache TTL in ms (0 = no cache). */
export const GUARDED_READS: Readonly<Record<string, number>> = {
  "models.list": 60_000,
  "commands.list": 30_000,
  "mono.emoji": 24 * 60 * 60_000,
  // Not cached here (the picture lives in the query cache): only deduped and limited, so a long chat cannot fill the desktop's queue.
  "conversation.attachment": 0,
  // Not cached: the Refresh button and the reset dialog re-read it on purpose. Dedupe and the limit still apply.
  "mono.profile": 0,
  "mono.browserApprovals": 0,
};

/** Reads that must not wait behind the others in the queue: the approval poll answers a person waiting for a card. They are still deduped. */
const PRIORITY_READS: ReadonlySet<string> = new Set(["mono.browserApprovals"]);

/** Cached answers kept per method (least recently used leave first), so 24 h of emoji cannot grow without bound. */
export const MAX_CACHE_ENTRIES_PER_METHOD = 500;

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
  method: string;
  promise: Promise<unknown>;
  /** Callers still waiting for this read. */
  refs: number;
  /** Set while the read waits for a slot: drops it from the queue. */
  cancelQueued: (() => void) | null;
  /** Aborted when the last caller leaves, so the transport stops waiting and the slot comes back. */
  controller: AbortController;
  /** False once a write that can change this answer was sent or finished: the answer is still returned, never cached. */
  cacheable: boolean;
  /** A `fresh` caller wants this read: it is sent even while the method cools down after a `busy`. */
  fresh: boolean;
}

interface CacheEntry {
  value: unknown;
  expires: number;
}

/** Whether a call changes something on the desktop. A method the protocol table does not know counts as a write. */
function isWrite(method: string, params: unknown): boolean {
  if (!Object.hasOwn(METHODS, method)) return true;
  const { class: kind } = METHODS[method as keyof typeof METHODS];
  if (kind === "read" || kind === "unsupportedWeb") return false;
  // `accounts.usage` is a poll until it carries `refresh: true` (the user's own Refresh).
  if (method === "accounts.usage") return (params as { refresh?: unknown } | null)?.refresh === true;
  return true;
}

export class RequestGuard {
  readonly #send: Send;
  readonly #now: () => number;
  readonly #max: number;
  readonly #inflight = new Map<string, Shared>();
  /** Per method, in least recently used order. */
  readonly #cache = new Map<string, Map<string, CacheEntry>>();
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

  /** Cached answers held now (for tests and diagnostics). */
  get cacheSize(): number {
    let size = 0;
    for (const bucket of this.#cache.values()) size += bucket.size;
    return size;
  }

  /** Drops every cached answer (reconnect, revoke). In-flight reads finish but are not cached. */
  clear(): void {
    this.#epoch += 1;
    this.#cache.clear();
    for (const shared of this.#inflight.values()) shared.cacheable = false;
    this.#inflight.clear();
    this.#busy.clear();
  }

  request(method: string, params: unknown, options: RequestOptions): Promise<unknown> {
    const ttl = GUARDED_READS[method];
    if (ttl === undefined) return this.#write(method, params, options);
    const key = `${method}\u0000${stableStringify(params)}`;
    // `fresh`: a refetch or invalidate of a query that already has data must see the desktop, not the cache.
    const fresh = options.fresh === true;
    if (!fresh) {
      const cached = this.#cacheGet(method, key);
      if (cached !== undefined) return Promise.resolve(cached.value);
    }
    let shared = this.#inflight.get(key);
    if (!shared) {
      if (!fresh) {
        const cooling = this.#cooldown(method);
        if (cooling) return Promise.reject(cooling);
      }
      const created: Shared = { method, promise: Promise.resolve(), refs: 0, cancelQueued: null, controller: new AbortController(), cacheable: true, fresh };
      created.promise = this.#run(key, method, params, ttl, created);
      shared = created;
      this.#inflight.set(key, created);
    } else if (fresh) {
      shared.fresh = true;
    }
    shared.refs += 1;
    const entry = shared;
    return withAbort(entry.promise, options.signal, () => {
      entry.refs -= 1;
      if (entry.refs > 0) return;
      // Nobody waits any more: leave the table now so the next request starts a new read instead of joining this one.
      if (this.#inflight.get(key) === entry) this.#inflight.delete(key);
      entry.cancelQueued?.();
      entry.controller.abort();
    });
  }

  #cacheGet(method: string, key: string): CacheEntry | undefined {
    const bucket = this.#cache.get(method);
    const entry = bucket?.get(key);
    if (!bucket || !entry) return undefined;
    bucket.delete(key);
    if (entry.expires <= this.#now()) return undefined;
    bucket.set(key, entry);
    return entry;
  }

  #cacheSet(method: string, key: string, value: unknown, ttl: number): void {
    let bucket = this.#cache.get(method);
    if (!bucket) {
      bucket = new Map();
      this.#cache.set(method, bucket);
    }
    const now = this.#now();
    for (const [other, entry] of bucket) if (entry.expires <= now) bucket.delete(other);
    bucket.delete(key);
    bucket.set(key, { value, expires: now + ttl });
    for (const oldest of bucket.keys()) {
      if (bucket.size <= MAX_CACHE_ENTRIES_PER_METHOD) break;
      bucket.delete(oldest);
    }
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

  /** Drops the cached reads a write of `method` can change, and keeps the reads already in flight from caching or being joined. */
  #invalidate(method: string): void {
    for (const rule of INVALIDATED_BY) {
      if (!method.startsWith(rule.writes)) continue;
      for (const prefix of rule.drops) {
        for (const name of [...this.#cache.keys()]) if (name.startsWith(prefix)) this.#cache.delete(name);
        for (const [key, shared] of [...this.#inflight]) {
          if (!shared.method.startsWith(prefix)) continue;
          shared.cacheable = false;
          this.#inflight.delete(key);
        }
      }
    }
  }

  async #write(method: string, params: unknown, options: RequestOptions): Promise<unknown> {
    // Only a real write invalidates. Invalidate when it is sent (reads in flight started before it) and when it ends
    // (reads started while it ran may have seen the old state), also when it fails: it may have been applied.
    const changes = isWrite(method, params);
    if (changes) this.#invalidate(method);
    try {
      return await this.#send(method, params, options);
    } finally {
      if (changes) this.#invalidate(method);
    }
  }

  async #run(key: string, method: string, params: unknown, ttl: number, shared: Shared): Promise<unknown> {
    const epoch = this.#epoch;
    const queued = !PRIORITY_READS.has(method);
    if (queued) {
      try {
        await this.#acquire(shared);
      } catch (error) {
        this.#drop(key, shared);
        throw error;
      }
    }
    try {
      if (shared.controller.signal.aborted) throw new LinkRequestError("The request was aborted", "aborted");
      // The cooldown may have started while this read waited in the queue.
      const cooling = shared.fresh ? null : this.#cooldown(method);
      if (cooling) throw cooling;
      const value = await this.#send(method, params, { signal: shared.controller.signal });
      // The user's Refresh got through: the desktop is not busy for this method any more.
      if (shared.fresh && epoch === this.#epoch) this.#busy.delete(method);
      if (ttl > 0 && epoch === this.#epoch && shared.cacheable) this.#cacheSet(method, key, value, ttl);
      return value;
    } catch (error) {
      if (error instanceof LinkRequestError && error.code === "busy" && epoch === this.#epoch && (shared.fresh || !this.#busy.has(method))) {
        const ms = Math.min(MAX_BUSY_COOLDOWN_MS, error.retryAfter !== undefined ? error.retryAfter * 1000 : DEFAULT_BUSY_COOLDOWN_MS);
        this.#busy.set(method, { until: this.#now() + ms, error });
      }
      throw error;
    } finally {
      if (queued) this.#release();
      this.#drop(key, shared);
    }
  }

  #drop(key: string, shared: Shared): void {
    if (this.#inflight.get(key) === shared) this.#inflight.delete(key);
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
