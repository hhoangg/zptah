// One open conversation: the `conversation.watch` registered on the link, its frames written to the
// query cache, the optimistic sends, and the typed hooks over the cache entry (architecture.md 3.2, 3.3).
//
// How a screen opens a conversation: `useConversation(conversationId)`. It shares one watcher per
// (query client, desktop, conversation), registers the watch with the connection (opened when `ready`,
// reopened after every reconnect with `from` set to the first turn held) and unregisters it on unmount.
import { queryOptions, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useEffect, useMemo } from "react";
import type { Approval, Attachment, ChiefExtra, CloudField, MessageQueue, ResultOf, UnsentField } from "@monoptah/protocol";
import { getLinkConnection, useLinkConnection, useLinkDesktopId, type LinkRequestError, type WatchRegistrationHandle } from "@/link";
import type { LinkClient } from "./client.ts";
import { getMutator } from "./mutations.ts";
import { loadPersistedTurns, persistTurns } from "./persist.ts";
import { LINK_QUERY_DEFAULTS, catalogKey, conversationKey } from "./queries.ts";
import {
  NO_APPROVALS,
  attachmentCount,
  countUserItems,
  emptyConversation,
  isAmbiguousError,
  reconcile,
  withFrames,
  withOptimistic,
  withOptimisticStatus,
  withRead,
  type ConversationState,
} from "./conversationState.ts";
import { SendMemory } from "./sendMemory.ts";
import { useLinkDataSync } from "./sync.ts";
import { applyFrames, type WatchFrameInput } from "./watchUpdates.ts";

/** When the watch ends with an error: read once, wait this long (doubling), then open the watch again (F-32, WorkspaceProvider.tsx:363-396). */
export const READ_POLL_MS = 1_000;
export const READ_POLL_MAX_MS = 8_000;
/** Recovery stops after this many failed reopens in a row; the next reconnect still reopens the watch. */
export const WATCH_RECOVERY_MAX = 6;
/** Errors that retrying cannot fix: the session is gone or this device may not see it. */
const PERMANENT_WATCH_ERRORS = new Set(["not_found", "revoked", "forbidden", "not_selected", "unsupported", "unsupported_target"]);

/** How many of the latest turns a watch opens on (and how many the persisted cache keeps). */
export const WATCH_TAIL = 30;

/** Per-call options of a send: `wake` is the user's consent to wake a stopped cloud instance (architecture.md 6.6). */
export interface SendOptions {
  wake?: boolean;
}

export interface SendResult {
  /** True when the desktop accepted the message. False means it shows "Not sent, retry". */
  sent: boolean;
  error?: string;
}

/** The reasons of `unsent` with a text of their own (sendErrors.ts); an older desktop sends none. */
const UNSENT_REASONS: ReadonlySet<string> = new Set(["wake_failed", "not_loaded", "wake_unfinished"]);

function unsentCode(unsent: UnsentField): string {
  return unsent.reason !== undefined && UNSENT_REASONS.has(unsent.reason) ? unsent.reason : "wake_failed";
}

function errorCode(error: unknown): string {
  if (error && typeof error === "object" && "code" in error && typeof (error as { code: unknown }).code === "string") {
    return (error as { code: string }).code;
  }
  return error instanceof Error ? error.message : String(error);
}

/**
 * The desktop said `cloud: null` for this session (read or frame): it is local again. The catalog card keeps no
 * cloud target, state or startup, so badges, the startup list and the wake notice go away now instead of at the
 * next catalog refresh. A read that merely omits `cloud` (marks not loaded yet) never gets here.
 */
export function clearCardCloud(queryClient: QueryClient, desktopId: string, conversationId: string): void {
  queryClient.setQueryData<ResultOf<"workspace.list">>(catalogKey(desktopId), (catalog) => {
    if (!catalog?.sessions.some((card) => card.id === conversationId && (card.target || card.cloudState || card.startup))) return catalog;
    return {
      ...catalog,
      sessions: catalog.sessions.map((card) => {
        if (card.id !== conversationId) return card;
        const { cloudState, startup, ...rest } = card;
        void cloudState;
        void startup;
        return { ...rest, target: { kind: "local" as const } };
      }),
    };
  });
}

export interface ConversationWatcherDeps {
  client: LinkClient;
  queryClient: QueryClient;
  conversationId: string;
}

/**
 * Owns the watch and the optimistic turns of one conversation. Frames and reads are written with
 * `queryClient.setQueryData` to `conversationKey`.
 */
export class ConversationWatcher {
  readonly conversationId: string;
  readonly #client: LinkClient;
  readonly #queryClient: QueryClient;
  readonly #key: ReturnType<typeof conversationKey>;
  #registration: WatchRegistrationHandle | null = null;
  /** Invalidates the callbacks of an earlier registration. */
  #gen = 0;
  #nulls = 0;
  #reopening = false;
  /** Counts the `unsent` fields heard: a slow lookup for an earlier one shows nothing. */
  #unsentSeq = 0;
  /** An `unsent` came for a message that was going out: the desktop is asked again after its answer. */
  #askAgain = false;
  #started = false;
  #recoveryTimer: ReturnType<typeof setTimeout> | null = null;
  #recoveries = 0;

  constructor(deps: ConversationWatcherDeps) {
    this.#client = deps.client;
    this.#queryClient = deps.queryClient;
    this.conversationId = deps.conversationId;
    this.#key = conversationKey(deps.client.desktopId, deps.conversationId);
  }

  get state(): ConversationState | undefined {
    return this.#queryClient.getQueryData<ConversationState>(this.#key);
  }

  /** What was sent from this device and may come back as `unsent`: it outlives this watcher. */
  get #sends(): SendMemory {
    return SendMemory.of(this.#queryClient, this.#client.desktopId, this.conversationId);
  }

  #update(change: (state: ConversationState) => ConversationState): void {
    this.#queryClient.setQueryData<ConversationState>(this.#key, (previous) => change(previous ?? emptyConversation()));
  }

  /** Registers the watch. The persisted turns show first when the cache has none (marked `cachedOnly`). */
  start(): void {
    if (this.#started) return;
    this.#started = true;
    globalThis.document?.addEventListener("visibilitychange", this.#onVisibility);
    this.#register();
    if (!this.state) {
      void loadPersistedTurns(this.#client.desktopId, this.conversationId).then((turns) => {
        if (!this.#started || !turns || this.state) return;
        this.#queryClient.setQueryData<ConversationState>(this.#key, { ...emptyConversation(), turns, cachedOnly: true });
      });
    }
  }

  /** Unregisters the watch and keeps the last turns for next time. */
  stop(): void {
    if (!this.#started) return;
    this.#started = false;
    globalThis.document?.removeEventListener("visibilitychange", this.#onVisibility);
    this.#gen += 1;
    this.#stopRecovery();
    this.#registration?.unregister();
    this.#registration = null;
    this.#save();
  }

  readonly #onVisibility = (): void => {
    if (globalThis.document?.hidden === true) this.#save();
  };

  #save(): void {
    const state = this.state;
    // A revoked desktop's data was wiped; never write it back (the adapter may be durable, W-12).
    if (this.#client.store.getState().revoked) return;
    if (state && !state.cachedOnly && state.turns.length > 0) void persistTurns(this.#client.desktopId, this.conversationId, state.turns);
  }

  /** Params of every open of the watch: from the first turn held, so history joins up (WorkspaceProvider.tsx:370-389). */
  watchParams(): { conversationId: string; tail: number; incremental: true; from?: string } {
    const state = this.state;
    const from = state && !state.cachedOnly ? state.turns[0]?.id : undefined;
    return { conversationId: this.conversationId, tail: WATCH_TAIL, incremental: true, ...(from ? { from } : {}) };
  }

  #register(): void {
    const gen = ++this.#gen;
    this.#registration = this.#client.registerWatch({
      method: "conversation.watch",
      reopenParams: () => this.watchParams(),
      onFrame: (frame) => {
        if (gen === this.#gen) this.#onFrame(frame);
      },
      onError: (error) => {
        if (gen !== this.#gen) return;
        this.#update((state) => ({ ...state, error: error.message }));
        this.#recover(error.code);
      },
      onDead: () => {
        // The connection reopens the watch itself; one read fills the gap meanwhile.
        if (gen === this.#gen) void this.read().catch(() => undefined);
      },
    });
  }

  /**
   * The watch ended with an error and is not reopened until the next reconnect. Like mobile: read once, wait
   * (1 s, doubling to 8 s), open the watch again. Bounded by `WATCH_RECOVERY_MAX`; never for a permanent error.
   */
  #recover(code: string | undefined): void {
    if (!this.#started || this.#recoveryTimer || (code !== undefined && PERMANENT_WATCH_ERRORS.has(code))) return;
    if (this.#recoveries >= WATCH_RECOVERY_MAX) return;
    const wait = Math.min(READ_POLL_MAX_MS, READ_POLL_MS * 2 ** this.#recoveries);
    this.#recoveries += 1;
    if (this.#client.store.getState().status === "ready") void this.read().catch(() => undefined);
    this.#recoveryTimer = setTimeout(() => {
      this.#recoveryTimer = null;
      // Not ready: the reconnect reopens every watch by itself.
      if (!this.#started || this.#client.store.getState().status !== "ready") return;
      this.#registration?.unregister();
      this.#register();
    }, wait);
  }

  #stopRecovery(): void {
    if (this.#recoveryTimer) clearTimeout(this.#recoveryTimer);
    this.#recoveryTimer = null;
  }

  #onFrame(frame: WatchFrameInput): void {
    // A frame means the watch is alive again.
    this.#stopRecovery();
    this.#recoveries = 0;
    const current = this.state ?? emptyConversation();
    const applied = applyFrames(current.turns, [frame]);
    if (!applied) {
      this.#reopen();
      return;
    }
    this.#nulls = 0;
    this.#update((state) => withFrames(state, applied));
    this.#dropUnsent(applied.unsent);
    if (applied.cloud === null) clearCardCloud(this.#queryClient, this.#client.desktopId, this.conversationId);
  }

  /** A frame named a turn the client never got: close the watch and open it again with `from`. */
  #reopen(): void {
    this.#nulls += 1;
    // A second miss in a row means the held turns do not join up: open on the latest turns instead.
    if (this.#nulls >= 2) this.#update((state) => ({ ...state, turns: [] }));
    this.#gen += 1;
    if (this.#reopening) return;
    this.#reopening = true;
    queueMicrotask(() => {
      this.#reopening = false;
      if (!this.#started) return;
      this.#registration?.unregister();
      this.#register();
    });
  }

  /** The fallback of mobile: read the whole conversation once (resync after a reconnect). */
  async read(): Promise<void> {
    const result = await this.#client.request("conversation.read", { conversationId: this.conversationId });
    this.#update((state) => withRead(state, result));
    this.#dropUnsent(result.unsent);
    if (result.cloud === null) clearCardCloud(this.#queryClient, this.#client.desktopId, this.conversationId);
  }

  /**
   * The desktop accepted a wake-send of this device and then dropped it (its `reason` says why): its turn becomes
   * "Not sent" again. It is known not to have gone out, so a retry is a new send that asks for the wake again.
   * A message this page does not know is looked up in the store (sent before a reload); failing that, a notice says it.
   */
  #dropUnsent(unsent: UnsentField | null | undefined): void {
    if (unsent === undefined) return;
    const seq = ++this.#unsentSeq;
    if (unsent === null) {
      if (this.state?.unsentNotice) this.#update((state) => ({ ...state, unsentNotice: null }));
      return;
    }
    const sends = this.#sends;
    if (sends.isOld(unsent.commandId, unsent.at) || this.#markUnsent(sends, unsent)) return;
    void sends.load().then(() => {
      if (!sends.current || seq !== this.#unsentSeq || sends.isOld(unsent.commandId, unsent.at) || this.#markUnsent(sends, unsent)) return;
      this.#update((state) => ({ ...state, unsentNotice: { commandId: unsent.commandId, code: unsentCode(unsent) } }));
    });
  }

  /** Shows the turn of `unsent` as "Not sent". False when this device does not know the message. */
  #markUnsent(sends: SendMemory, unsent: UnsentField): boolean {
    const id = sends.turnOf(unsent.commandId);
    const held = id === undefined ? undefined : sends.held.get(id);
    if (id === undefined || !held) return false;
    const turn = this.state?.optimistic.find((other) => other.id === id);
    if (turn?.status === "sending") {
      // About this try or about an earlier one with the same command id: only the desktop knows, after its answer.
      this.#askAgain = true;
      return true;
    }
    sends.dropped(unsent.commandId, unsent.at);
    // Every read repeats the field.
    if (turn?.status === "not_sent" && !isAmbiguousError(turn.error)) return true;
    sends.held.set(id, { ...held, wake: false, fresh: false, unsure: false });
    const patch = { status: "not_sent" as const, error: unsentCode(unsent) };
    this.#update((state) =>
      turn
        ? withOptimisticStatus(state, id, patch)
        : withOptimistic(state, { id, text: held.text, at: held.at, attachments: held.lost || attachmentCount(held.attachments), baseline: this.#baseline(state, id), ...patch }),
    );
    return true;
  }

  /** The user read the notice about an unknown message. */
  dismissUnsent(): void {
    const notice = this.state?.unsentNotice;
    if (!notice) return;
    this.#sends.settle(notice.commandId);
    this.#update((state) => ({ ...state, unsentNotice: null }));
  }

  /**
   * Sends a message: an optimistic turn first, then the desktop answer decides what it shows. `wake: true` is only
   * ever passed by a caller that showed the cost notice and got the user's confirmation. A `wake_required` answer
   * removes the optimistic turn again: the caller still holds the text (the draft), asks, and sends once more.
   */
  async send(text: string, attachments?: Attachment[], options: SendOptions = {}): Promise<SendResult> {
    const sends = this.#sends;
    sends.prune((turn) => this.#shows(turn));
    const id = sends.nextId();
    const at = Date.now();
    sends.held.set(id, { text, attachments, lost: 0, wake: options.wake === true, fresh: true, at });
    this.#update((state) =>
      withOptimistic(state, { id, text, at, attachments: attachmentCount(attachments), status: "sending", baseline: this.#baseline(state, id) }),
    );
    return this.#deliver(id);
  }

  /**
   * User action only: sends a "Not sent" message again with the same command id. The answer of the first try may have
   * been lost, so exactly the same call goes out first, `wake` included: a changed one would get a new id and could
   * send the message twice. Only when the desktop says that nothing was sent (`wake_required`) is a new `wake` used.
   */
  async retry(id: string, options: SendOptions = {}): Promise<SendResult> {
    const turn = this.state?.optimistic.find((other) => other.id === id);
    const sends = this.#sends;
    const held = sends.held.get(id);
    if (!turn || turn.status !== "not_sent" || !held) return { sent: false, error: "nothing_to_retry" };
    if (held.lost > 0) {
      this.#update((state) => withOptimisticStatus(state, id, { status: "not_sent", error: "attachments_lost" }));
      return { sent: false, error: "attachments_lost" };
    }
    // The text lives only in this turn, so a refused retry keeps it as "Not sent".
    const wake = options.wake === true;
    const known = turn.error === "wake_required" || (turn.error !== undefined && UNSENT_REASONS.has(turn.error));
    sends.held.set(id, { ...held, wake: known ? wake : held.wake, fresh: false });
    const dropped = sends.droppedCommand(id);
    if (dropped !== undefined) sends.tryAgain(dropped);
    this.#update((state) => withOptimisticStatus({ ...state, optimistic: state.optimistic.map((o) => (o.id === id ? { ...o, baseline: this.#baseline(state, id) } : o)) }, id, { status: "sending" }));
    if (dropped !== undefined) {
      // Another tab of this device may have sent it again already.
      await sends.load();
      if (sends.isSettled(dropped)) {
        sends.held.delete(id);
        this.#update((state) => ({ ...state, optimistic: state.optimistic.filter((other) => other.id !== id) }));
        return { sent: false, error: "nothing_to_retry" };
      }
      sends.settle(dropped);
    }
    let result = await this.#deliver(id);
    if (result.error === "wake_required" && wake && !known && !held.wake) {
      sends.held.set(id, { ...held, wake: true, fresh: false });
      this.#update((state) => withOptimisticStatus(state, id, { status: "sending" }));
      result = await this.#deliver(id);
    }
    if (dropped !== undefined && !result.sent && !isAmbiguousError(result.error)) sends.restore(dropped, id);
    return result;
  }

  #baseline(state: ConversationState, ownId: string): number {
    return countUserItems(state.turns) + state.optimistic.filter((turn) => turn.id !== ownId && turn.status !== "not_sent").length;
  }

  #shows(turnId: string): boolean {
    return this.state?.optimistic.some((turn) => turn.id === turnId) === true;
  }

  async #deliver(id: string): Promise<SendResult> {
    const result = await this.#request(id);
    if (this.#askAgain) {
      this.#askAgain = false;
      void this.read().catch(() => undefined);
    }
    return result;
  }

  async #request(id: string): Promise<SendResult> {
    const sends = this.#sends;
    const params = sends.held.get(id);
    if (!params) return { sent: false, error: "nothing_to_retry" };
    let commandId = "";
    try {
      await getMutator(this.#client).mutate(
        "conversation.send",
        {
          conversationId: this.conversationId,
          text: params.text,
          ...(params.attachments?.length ? { attachments: params.attachments } : {}),
          ...(params.wake ? { wake: true as const } : {}),
        },
        (sent) => {
          commandId = sent;
          if (params.wake) sends.waits(sent, id, (turn) => this.#shows(turn));
        },
      );
    } catch (error) {
      // Never re-sent here: after a reconnect the state is re-read, and the turn reconciles or stays "Not sent".
      const code = errorCode(error);
      if (isAmbiguousError(code)) sends.held.set(id, { ...params, unsure: true });
      else if (params.wake && !params.unsure) sends.settle(commandId);
      if (code === "wake_required" && params.fresh && !params.wake) {
        // Nothing was sent. The caller still holds the text, so no "Not sent" turn is left behind.
        sends.held.delete(id);
        this.#update((state) => ({ ...state, optimistic: state.optimistic.filter((turn) => turn.id !== id) }));
        return { sent: false, error: code };
      }
      this.#update((state) => reconcile(withOptimisticStatus(state, id, { status: "not_sent", error: code })));
      return { sent: false, error: code };
    }
    // An accepted wake-send waits for the instance: its text is kept until it is known to have gone out or not.
    if (!params.wake) sends.held.delete(id);
    this.#update((state) => reconcile(withOptimisticStatus(state, id, { status: "sent" })));
    return { sent: true };
  }
}

// --- Registry: one watcher per query client, desktop and conversation ---

interface Entry {
  watcher: ConversationWatcher;
  refs: number;
}

const registries = new WeakMap<QueryClient, Map<string, Entry>>();

/** Conversations whose watch is open for this client and desktop (the resync reads them again). */
export function openConversationWatchers(queryClient: QueryClient, desktopId: string): ConversationWatcher[] {
  const out: ConversationWatcher[] = [];
  for (const [key, entry] of registries.get(queryClient) ?? []) if (key.startsWith(`${desktopId}\u0000`)) out.push(entry.watcher);
  return out;
}

export interface ConversationHandle {
  readonly watcher: ConversationWatcher;
  /** Releases this user of the watcher; the last release unregisters the watch. */
  close(): void;
}

/** Non-React way to open a conversation (the hook uses it). Ref counted. */
export function openConversation(queryClient: QueryClient, client: LinkClient, conversationId: string): ConversationHandle {
  let registry = registries.get(queryClient);
  if (!registry) {
    registry = new Map();
    registries.set(queryClient, registry);
  }
  const key = `${client.desktopId}\u0000${conversationId}`;
  let entry = registry.get(key);
  if (!entry) {
    entry = { watcher: new ConversationWatcher({ client, queryClient, conversationId }), refs: 0 };
    registry.set(key, entry);
  }
  entry.refs += 1;
  entry.watcher.start();
  const owned = entry;
  let closed = false;
  return {
    watcher: owned.watcher,
    close() {
      if (closed) return;
      closed = true;
      owned.refs -= 1;
      if (owned.refs === 0) {
        owned.watcher.stop();
        registry.delete(key);
      }
    },
  };
}

// --- Query options and hooks ---

/** `conversation.read` into the conversation entry; also the fallback for a caller that does not watch. */
export function conversationQueryOptions(desktopId: string, conversationId: string, extras: { connection?: LinkClient } = {}) {
  return queryOptions<ConversationState, LinkRequestError>({
    ...LINK_QUERY_DEFAULTS,
    queryKey: conversationKey(desktopId, conversationId),
    queryFn: async ({ client: queryClient, signal }) => {
      const result: ResultOf<"conversation.read"> = await (extras.connection ?? getLinkConnection(desktopId)).request(
        "conversation.read",
        { conversationId },
        { signal },
      );
      if (result.cloud === null) clearCardCloud(queryClient, desktopId, conversationId);
      return withRead(queryClient.getQueryData<ConversationState>(conversationKey(desktopId, conversationId)) ?? emptyConversation(), result);
    },
  });
}

export interface UseConversationResult {
  /** Undefined until the first frame, read or persisted entry arrives. */
  state: ConversationState | undefined;
  send(text: string, attachments?: Attachment[], options?: SendOptions): Promise<SendResult>;
  /** Re-sends a "Not sent" message with its command id. Call it from a user action only. */
  retry(optimisticId: string, options?: SendOptions): Promise<SendResult>;
  /** Takes `state.unsentNotice` away for good. */
  dismissUnsent(): void;
}

/** Opens the conversation watch for the lifetime of the component and returns its state and send API. */
export function useConversation(conversationId: string): UseConversationResult {
  const desktopId = useLinkDesktopId();
  const client = useLinkConnection();
  const queryClient = useQueryClient();
  useLinkDataSync();
  useEffect(() => {
    const handle = openConversation(queryClient, client, conversationId);
    return () => handle.close();
  }, [queryClient, client, conversationId]);
  const { data } = useQuery({ ...conversationQueryOptions(desktopId, conversationId), enabled: false });
  return useMemo(
    () => ({
      state: data,
      send: async (text, attachments, options) => {
        const handle = openConversation(queryClient, client, conversationId);
        try {
          return await handle.watcher.send(text, attachments, options);
        } finally {
          handle.close();
        }
      },
      retry: async (id, options) => {
        const handle = openConversation(queryClient, client, conversationId);
        try {
          return await handle.watcher.retry(id, options);
        } finally {
          handle.close();
        }
      },
      dismissUnsent: () => {
        const handle = openConversation(queryClient, client, conversationId);
        handle.watcher.dismissUnsent();
        handle.close();
      },
    }),
    [data, queryClient, client, conversationId],
  );
}

function useConversationSelect<T>(sessionId: string, select: (state: ConversationState) => T): T | undefined {
  const desktopId = useLinkDesktopId();
  return useQuery({ ...conversationQueryOptions(desktopId, sessionId), enabled: false, select }).data;
}

/** The `cloud` field of the conversation (from reads and frames), or undefined for a local session. */
export function useCloud(sessionId: string): CloudField | undefined {
  return useConversationSelect(sessionId, (state) => state.cloud);
}

/** The Chief conversation's proposals as the last read or frame said (undefined elsewhere, and on a desktop without the Chief). */
export function useChiefExtra(sessionId: string): ChiefExtra | undefined {
  return useConversationSelect(sessionId, (state) => state.chief);
}

/** The messages waiting to be sent, or null. */
export function useMessageQueue(sessionId: string): MessageQueue | null {
  return useConversationSelect(sessionId, (state) => state.queue) ?? null;
}

/** The pending tool approvals of the conversation. Empty when there are none or the desktop does not advertise `approvals`. */
export function useApprovals(sessionId: string): Approval[] {
  return useConversationSelect(sessionId, (state) => state.approvals) ?? NO_APPROVALS;
}

/** How many times the desktop sent the `approvals` field for this conversation; see `ConversationState.approvalsSeq`. */
export function useApprovalsSeq(sessionId: string): number {
  return useConversationSelect(sessionId, (state) => state.approvalsSeq) ?? 0;
}
