// The messages waiting to be sent, above the composer (capability `messageQueue`): a session's follow-up queue or a
// Mono's outbox, as the desktop shows it. The desktop says what each message allows (`canEdit`, `canRemove`,
// `canSend`) and every change names the version shown here, so it never lands on words this device has not seen.
import { useState } from "react";
import type { QueuedMessage, QueueOutcome, ResultOf } from "@monoptah/protocol";
import { useLinkMutation, useMessageQueue } from "@/data";
import { useLinkState } from "@/link";
import { useCapability } from "@/version";
import { Button } from "@/ui/button";
import { Glass } from "@/ui/Glass";
import { Pencil, X } from "@/ui/icons";

export const QUEUE_NOTICES: Readonly<Record<Exclude<QueueOutcome, "done">, string>> = {
  changed: "This message changed on the computer. Check it and try again.",
  alreadySent: "Already sent.",
  gone: "This message is no longer waiting.",
  unavailable: "The computer can't do that with this message right now.",
};
export const QUEUE_UNCONFIRMED = "Could not confirm the change. Check the list and try again.";

interface Draft {
  id: string;
  version: string;
  text: string;
}

export function MessageQueue({ sessionId, readOnly }: { sessionId: string; readOnly: boolean }) {
  const supported = useCapability("messageQueue");
  const queue = useMessageQueue(sessionId);
  const permission = useLinkState((state) => state.permission);
  const status = useLinkState((state) => state.status);
  const edit = useLinkMutation("conversation.waitingEdit");
  const remove = useLinkMutation("conversation.waitingRemove");
  const send = useLinkMutation("conversation.waitingSend");
  const [draft, setDraft] = useState<Draft | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const items = queue?.items ?? [];
  // A draft outlives its message: typed words are not thrown away because the desktop sent or removed it.
  const orphan = draft && !items.some((item) => item.id === draft.id) ? draft : null;
  if (!supported || (items.length === 0 && !orphan && !notice)) return null;

  const control = !readOnly && permission === "control";
  const locked = busy || status !== "ready";

  const run = async (change: () => Promise<ResultOf<"conversation.waitingSend">>): Promise<QueueOutcome | null> => {
    setBusy(true);
    setNotice(null);
    try {
      const { outcome } = await change();
      if (outcome !== "done") setNotice(QUEUE_NOTICES[outcome]);
      return outcome;
    } catch {
      setNotice(QUEUE_UNCONFIRMED);
      return null;
    } finally {
      setBusy(false);
    }
  };
  const ref = (item: { id: string; version: string }) => ({ conversationId: sessionId, messageId: item.id, version: item.version });

  const save = async (version: string) => {
    if (!draft) return;
    const outcome = await run(() => edit.mutateAsync({ ...ref({ id: draft.id, version }), text: draft.text }));
    if (outcome === "done" || outcome === "alreadySent") setDraft(null);
  };

  const editor = (current: QueuedMessage | null) => {
    if (!draft) return null;
    // Changed on the desktop while typing: its words are shown, and only then may they be replaced.
    const stale = current !== null && current.version !== draft.version;
    return (
      <div className="flex w-full flex-col gap-2">
        <textarea
          aria-label="Edit waiting message"
          className="w-full rounded-row border border-stroke bg-fill px-3 py-2 text-body"
          rows={3}
          value={draft.text}
          onChange={(event) => setDraft({ ...draft, text: event.target.value })}
        />
        {stale ? <p className="text-small text-muted-text [overflow-wrap:anywhere]">Now on the computer: {current.text}</p> : null}
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" size="pill" onClick={() => setDraft(null)}>
            Cancel
          </Button>
          <Button type="button" size="pill" disabled={locked} onClick={() => void save(current?.version ?? draft.version)}>
            {stale ? "Replace" : "Save"}
          </Button>
        </div>
      </div>
    );
  };

  return (
    <section aria-label="Waiting messages" className="pb-2">
      {notice ? (
        <p role="alert" className="px-4 pb-2 text-meta text-deletions">
          {notice}
        </p>
      ) : null}
      {items.length > 0 || orphan ? (
        <Glass className="max-h-64 overflow-y-auto rounded-sheet px-3 py-2">
          {queue?.paused ? <p className="pb-1 text-small text-muted-text">Queue paused on the computer</p> : null}
          <ul className="flex flex-col divide-y divide-stroke">
            {items.map((item) => (
              <li key={item.id} className="flex items-center gap-2 py-1.5">
                {control && draft?.id === item.id ? (
                  editor(item)
                ) : (
                  <>
                    <div className="min-w-0 flex-1">
                      <p className="line-clamp-2 text-body [overflow-wrap:anywhere]">{item.text}</p>
                      {item.attachments?.length ? <p className="truncate text-small text-muted-text">{item.attachments.map((file) => file.name).join(", ")}</p> : null}
                      {item.sending || item.failed || item.mode ? (
                        <p className="text-small text-muted-text">{[item.mode, item.sending ? "Sending" : null, item.failed ? "Not sent" : null].filter(Boolean).join(" · ")}</p>
                      ) : null}
                    </div>
                    {control && item.canSend ? (
                      <Button type="button" variant="outline" size="pill" disabled={locked} onClick={() => void run(() => send.mutateAsync(ref(item)))}>
                        Send now
                      </Button>
                    ) : null}
                    {control && item.canEdit ? (
                      <Button type="button" variant="ghost" size="circle" aria-label="Edit waiting message" disabled={locked} onClick={() => setDraft({ id: item.id, version: item.version, text: item.text })}>
                        <Pencil size={16} />
                      </Button>
                    ) : null}
                    {control && item.canRemove ? (
                      <Button type="button" variant="ghost" size="circle" aria-label="Remove waiting message" disabled={locked} onClick={() => void run(() => remove.mutateAsync(ref(item)))}>
                        <X size={16} />
                      </Button>
                    ) : null}
                  </>
                )}
              </li>
            ))}
            {control && orphan ? <li className="py-1.5">{editor(null)}</li> : null}
          </ul>
        </Glass>
      ) : null}
    </section>
  );
}
