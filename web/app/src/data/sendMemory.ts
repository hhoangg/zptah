// What a conversation remembers about the messages sent from this device until each one is known to have gone out
// or not. The desktop accepts a `wake: true` send at once and may say much later (`unsent`) that it dropped it, so
// this outlives the watcher: it sits in the query cache next to the conversation (a sign-out or a revoke removes it
// with the rest of the desktop), and what an `unsent` needs after a reload goes through the encrypted cache.
import type { QueryClient } from "@tanstack/react-query";
import type { Attachment } from "@monoptah/protocol";
import { attachmentCount } from "./conversationState.ts";
import { loadPersistedSends, persistSends, type PersistedSends } from "./persist.ts";

/** At most this many accepted wake-sends are remembered, in case the wake fails and the desktop drops the message. */
const MAX_WAKING = 16;
/** Commands whose outcome the user has dealt with; the desktop may still repeat its `unsent`. */
const MAX_SETTLED = 64;
/** A wake ends within minutes; after this a stored message is no longer worth keeping. */
const MAX_AGE_MS = 2 * 60 * 60 * 1000;

export interface HeldSend {
  text: string;
  attachments: Attachment[] | undefined;
  /** Files that went with the message and are gone (they are not kept over a reload). */
  lost: number;
  wake: boolean;
  /** The first try: its caller still holds the text. */
  fresh: boolean;
  /** An earlier try may have reached the desktop, so a later refusal does not end its command. */
  unsure?: boolean;
  at: number;
}

/**
 * Forgets what was sent, of one desktop or of all. Call it before the encrypted cache is wiped: a write that is on
 * its way then sees that it may no longer store anything.
 */
export function forgetSends(queryClient: QueryClient, desktopId?: string): void {
  queryClient.removeQueries({
    predicate: ({ queryKey }) => queryKey[0] === "link" && queryKey[2] === "sends" && (desktopId === undefined || queryKey[1] === desktopId),
  });
}

export class SendMemory {
  /** The content of each optimistic turn that may have to be sent again, by turn id. */
  readonly held = new Map<string, HeldSend>();
  /** Wake-sends by command id: the optimistic turn each one is. */
  readonly #waking = new Map<string, string>();
  readonly #settled = new Set<string>();
  /** Commands that were settled and then sent again with the same id, until the store knows. */
  readonly #reopened = new Set<string>();
  /** When the last `unsent` heard for a command was made (its `at`). */
  readonly #heard = new Map<string, number>();
  /** Commands sent again since their `unsent`: the same report repeated is old news. */
  readonly #again = new Set<string>();
  readonly #desktopId: string;
  readonly #conversationId: string;
  readonly #current: (memory: SendMemory) => boolean;
  #next = 1;
  #io: Promise<void> = Promise.resolve();

  private constructor(desktopId: string, conversationId: string, current: (memory: SendMemory) => boolean) {
    this.#desktopId = desktopId;
    this.#conversationId = conversationId;
    this.#current = current;
  }

  /** The memory of this conversation in `queryClient`, made on first use. */
  static of(queryClient: QueryClient, desktopId: string, conversationId: string): SendMemory {
    const key = ["link", desktopId, "sends", conversationId] as const;
    const known = queryClient.getQueryData<SendMemory>(key);
    if (known) return known;
    const memory = new SendMemory(desktopId, conversationId, (self) => queryClient.getQueryData(key) === self);
    // Nothing observes this entry, so it must not be collected as unused.
    queryClient.setQueryDefaults(key, { gcTime: Infinity, structuralSharing: false });
    queryClient.setQueryData(key, memory);
    return memory;
  }

  /** False once the desktop was signed out or removed: nothing may be written for it any more. */
  get current(): boolean {
    return this.#current(this);
  }

  /** A new optimistic turn id: `pending:<n>`. */
  nextId(): string {
    return `pending:${this.#next++}`;
  }

  turnOf(commandId: string): string | undefined {
    return this.#waking.get(commandId);
  }

  isSettled(commandId: string): boolean {
    return this.#settled.has(commandId);
  }

  /** The user dealt with this report already, by a new try or by dismissing it. */
  isOld(commandId: string, at: number): boolean {
    return this.#settled.has(commandId) || (this.#again.has(commandId) && at <= (this.#heard.get(commandId) ?? -Infinity));
  }

  /** The desktop reported `commandId` as dropped. */
  dropped(commandId: string, at: number): void {
    this.#heard.set(commandId, at);
    this.#again.delete(commandId);
  }

  /** The user sends the message of the dropped `commandId` again. */
  tryAgain(commandId: string): void {
    this.#again.add(commandId);
  }

  /** The new try of the dropped `commandId` did not go out either: its text is needed as before. */
  restore(commandId: string, turnId: string): void {
    this.#again.delete(commandId);
    if (this.#settled.delete(commandId)) this.#reopened.add(commandId);
    this.#waking.set(commandId, turnId);
    this.#save();
  }

  /** Forgets the content of turns that are gone and that no `unsent` can bring back. */
  prune(shown: (turnId: string) => boolean): void {
    const waiting = new Set(this.#waking.values());
    for (const turn of this.held.keys()) if (!shown(turn) && !waiting.has(turn)) this.held.delete(turn);
  }

  /** The command of `turnId` that the desktop reported as dropped and that nothing replaced yet. */
  droppedCommand(turnId: string): string | undefined {
    for (const [command, turn] of this.#waking) if (turn === turnId && this.#heard.has(command)) return command;
    return undefined;
  }

  /** The wake-send `commandId` goes out for `turnId`. `shown` tells which other turns are still on the screen. */
  waits(commandId: string, turnId: string, shown: (turnId: string) => boolean): void {
    if (this.#settled.delete(commandId)) this.#reopened.add(commandId);
    this.#waking.delete(commandId);
    this.#waking.set(commandId, turnId);
    for (const [command, turn] of this.#waking) {
      if (turn === turnId) continue;
      if (this.#waking.size > MAX_WAKING) {
        this.#waking.delete(command);
        if (!shown(turn)) this.held.delete(turn);
        continue;
      }
      // Its message is in the transcript, so it very likely went out: the text is enough from here on.
      const held = shown(turn) ? undefined : this.held.get(turn);
      if (held?.attachments) this.held.set(turn, { ...held, attachments: undefined, lost: attachmentCount(held.attachments) });
    }
    this.#save();
  }

  /** Nothing more is to be told about `commandId`: a repeated `unsent` for it is old news. */
  settle(commandId: string): void {
    this.#waking.delete(commandId);
    this.#reopened.delete(commandId);
    this.#settled.add(commandId);
    for (const old of this.#settled) {
      if (this.#settled.size <= MAX_SETTLED) break;
      this.#settled.delete(old);
    }
    this.#save();
  }

  /** Takes over what an earlier page, or another tab, stored. */
  load(): Promise<void> {
    return this.#enqueue(async () => {
      const stored = await loadPersistedSends(this.#desktopId, this.#conversationId);
      if (!this.current) return;
      for (const id of stored.settled) {
        if (this.#reopened.has(id)) continue;
        this.#waking.delete(id);
        this.#settled.add(id);
      }
      for (const send of stored.waking) {
        if (this.#waking.has(send.commandId) || this.#settled.has(send.commandId) || Date.now() - send.at > MAX_AGE_MS) continue;
        const turn = this.nextId();
        this.#waking.set(send.commandId, turn);
        this.held.set(turn, { text: send.text, attachments: undefined, lost: send.attachments, wake: true, fresh: false, at: send.at });
      }
    });
  }

  #save(): void {
    void this.#enqueue(async () => {
      const stored = await loadPersistedSends(this.#desktopId, this.#conversationId);
      // Another tab may have written since: its entries stay, and what either tab settled stays settled.
      const settled = new Set([...stored.settled.filter((id) => !this.#reopened.has(id)), ...this.#settled]);
      const waking = new Map(stored.waking.map((send) => [send.commandId, send]));
      for (const [commandId, turn] of this.#waking) {
        const held = this.held.get(turn);
        if (held) waking.set(commandId, { commandId, text: held.text, at: held.at, attachments: held.lost || attachmentCount(held.attachments) });
      }
      const next: PersistedSends = {
        waking: [...waking.values()]
          .filter((send) => !settled.has(send.commandId) && Date.now() - send.at <= MAX_AGE_MS)
          .sort((a, b) => a.at - b.at)
          .slice(-MAX_WAKING),
        settled: [...settled].slice(-MAX_SETTLED),
      };
      if (!this.current) return;
      this.#reopened.clear();
      await persistSends(this.#desktopId, this.#conversationId, next);
    });
  }

  #enqueue(task: () => Promise<void>): Promise<void> {
    this.#io = this.#io.then(task).catch(() => undefined);
    return this.#io;
  }
}
