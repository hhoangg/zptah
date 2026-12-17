// The shared vault (`vault.*`): one for the whole app, not per Mono. Monos type its values into pages without seeing
// them. This page lists the entries (never a value), adds, edits and deletes them, and reveals one value at a time,
// each time behind a fresh passkey ticket (the same ticket flow as a raise of a Mono's browser). A revealed value
// lives only in this component's state: it is hidden again on "Hide", on any other change and when the page closes.
import { useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import type { VaultEntry } from "@monoptah/protocol";
import { linkKey, useLinkMutation, useLinkQuery } from "@/data";
import { isApiError } from "@/features/accounts/api";
import { ReauthCancelledError } from "@/features/accounts/queries";
import { requestVaultTicket } from "@/features/desktops/api";
import { useThisDevice } from "@/features/desktops/thisDevice";
import { useReadOnly } from "@/features/sessions/WorkspaceFrame";
import { Button } from "@/ui/button";
import { ConfirmDialog } from "@/ui/ConfirmDialog";
import { DelayedSpinner } from "@/ui/DelayedSpinner";
import { Field } from "@/ui/Field";
import { Icon } from "@/ui/Icon";
import { Notice } from "@/ui/Notice";

export const VAULT_INTRO = "Passwords, codes and other secrets every Mono can use. Monos type them into pages without seeing them; only you can reveal a value.";
export const VAULT_READ_ONLY_NOTE = "This device can only read. Open the vault from a device with Control.";

const MAX_VALUE_BYTES = 8192;

function failure(error: unknown, fallback: string): string {
  if (error instanceof ReauthCancelledError) return "Passkey confirmation was cancelled. Try again to retry.";
  if (isApiError(error, "rate_limited")) return "Too many attempts. Wait a few minutes and try again.";
  const code = (error as { code?: unknown } | null)?.code;
  if (code === "fresh_required") return "Confirm with your passkey and try again.";
  if (code === "unsupported") return "Update zptah on the computer to use the vault from here.";
  if (code === "read_only") return VAULT_READ_ONLY_NOTE;
  if (code === "not_found") return "That entry is no longer in the vault.";
  return error instanceof Error && error.message ? error.message : fallback;
}

type Draft = { name: string; value: string; origin: string; username: string; note: string };
const EMPTY_DRAFT: Draft = { name: "", value: "", origin: "", username: "", note: "" };

/** The vault page of a desktop. A read-only device sees a note only: every vault call needs Control. */
export function VaultScreen({ desktopId }: { desktopId: string }) {
  const readOnly = useReadOnly();
  if (readOnly) return <Notice>{VAULT_READ_ONLY_NOTE}</Notice>;
  return <Vault desktopId={desktopId} />;
}

function Vault({ desktopId }: { desktopId: string }) {
  const queryClient = useQueryClient();
  const device = useThisDevice();
  const list = useLinkQuery("vault.list", {}, { staleTime: 0, refetchOnMount: "always" });
  const add = useLinkMutation("vault.add");
  const update = useLinkMutation("vault.update");
  const remove = useLinkMutation("vault.remove");
  const reveal = useLinkMutation("vault.reveal");
  // `null`: no form; `"new"`: adding; an entry: editing it.
  const [editing, setEditing] = useState<VaultEntry | "new" | null>(null);
  const [deleting, setDeleting] = useState<VaultEntry | null>(null);
  const [revealed, setRevealed] = useState<{ id: string; value: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refresh = () => queryClient.invalidateQueries({ queryKey: linkKey(desktopId, "vault.list", {}) });

  const run = async (work: () => Promise<unknown>, fallback: string): Promise<boolean> => {
    setBusy(true);
    setError(null);
    try {
      await work();
      return true;
    } catch (reason) {
      setError(failure(reason, fallback));
      return false;
    } finally {
      setBusy(false);
    }
  };

  // A fresh passkey ticket (scope `vault`): revealing a value, removing an entry and changing its site or value need
  // one, so a device cannot re-point an entry and have a Mono type it elsewhere.
  const vaultTicket = async () => {
    if (!device?.deviceId) throw new Error("This browser is not registered with your account yet.");
    return requestVaultTicket(desktopId, device.deviceId);
  };

  const doReveal = (entry: VaultEntry) =>
    void run(async () => {
      const ticket = await vaultTicket();
      const { value } = await reveal.mutateAsync({ name: entry.id, ticket });
      setRevealed({ id: entry.id, value });
    }, "Could not reveal the value.");

  const save = async (draft: Draft) => {
    const target = editing;
    setRevealed(null);
    const ok = await run(async () => {
      if (target === "new") {
        await add.mutateAsync({
          name: draft.name.trim(),
          value: draft.value,
          ...(draft.origin.trim() ? { origin: draft.origin.trim() } : {}),
          ...(draft.username.trim() ? { username: draft.username.trim() } : {}),
          ...(draft.note.trim() ? { note: draft.note.trim() } : {}),
        });
      } else if (target) {
        const originChanged = draft.origin.trim() !== (target.origin ?? "");
        const ticket = draft.value || originChanged ? await vaultTicket() : undefined;
        await update.mutateAsync({
          name: target.id,
          ...(ticket ? { ticket } : {}),
          ...(draft.name.trim() !== target.name ? { newName: draft.name.trim() } : {}),
          ...(draft.value ? { value: draft.value } : {}),
          // An empty field clears it on the desktop; an unchanged one is not sent.
          ...(originChanged ? { origin: draft.origin.trim() } : {}),
          ...(draft.username.trim() !== (target.username ?? "") ? { username: draft.username.trim() } : {}),
          ...(draft.note.trim() !== (target.note ?? "") ? { note: draft.note.trim() } : {}),
        });
      }
      await refresh();
    }, "Could not save the entry.");
    if (ok) setEditing(null);
  };

  const confirmDelete = async () => {
    const entry = deleting;
    if (!entry) return;
    setRevealed(null);
    const ok = await run(async () => {
      const ticket = await vaultTicket();
      await remove.mutateAsync({ name: entry.id, ticket });
      await refresh();
    }, "Could not delete the entry.");
    if (ok) setDeleting(null);
  };

  const entries = list.data?.entries ?? [];
  return (
    <div data-testid="vault-screen" className="flex flex-col gap-4">
      <p className="text-row text-muted-text">{VAULT_INTRO}</p>
      {editing ? (
        <VaultForm key={editing === "new" ? "new" : editing.id} entry={editing === "new" ? null : editing} busy={busy} onCancel={() => setEditing(null)} onSave={(draft) => void save(draft)} />
      ) : (
        <div>
          <Button
            type="button"
            onClick={() => {
              setError(null);
              setRevealed(null);
              setEditing("new");
            }}
          >
            Add an entry
          </Button>
        </div>
      )}
      {error ? <Notice variant="error">{error}</Notice> : null}
      {!list.data ? (
        list.isError ? (
          <Notice variant="error">{failure(list.error, "Could not read the vault.")}</Notice>
        ) : (
          <DelayedSpinner label="Loading the vault" />
        )
      ) : entries.length === 0 ? (
        <p className="text-small text-muted-text">The vault is empty.</p>
      ) : (
        <ul aria-label="Vault entries" className="flex flex-col divide-y divide-stroke rounded-row border border-stroke">
          {entries.map((entry) => {
            const shown = revealed?.id === entry.id ? revealed.value : null;
            return (
              <li key={entry.id} data-testid="vault-entry" className="flex flex-col gap-1 px-3 py-2">
                <div className="flex items-center gap-2">
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-row">{entry.name}</span>
                    {[entry.username, entry.origin].some(Boolean) ? <span className="block truncate text-meta text-muted-text">{[entry.username, entry.origin].filter(Boolean).join("  ")}</span> : null}
                    {entry.note ? <span className="block text-meta text-muted-text">{entry.note}</span> : null}
                  </span>
                  {shown === null ? (
                    <Button type="button" variant="ghost" size="sm" disabled={busy} aria-label={`Reveal ${entry.name}`} onClick={() => doReveal(entry)}>
                      Reveal
                    </Button>
                  ) : (
                    <Button type="button" variant="ghost" size="sm" aria-label={`Hide ${entry.name}`} onClick={() => setRevealed(null)}>
                      Hide
                    </Button>
                  )}
                  <button
                    type="button"
                    aria-label={`Edit ${entry.name}`}
                    disabled={busy}
                    onClick={() => {
                      setError(null);
                      setRevealed(null);
                      setEditing(entry);
                    }}
                    className="grid size-9 place-items-center rounded-pill hover:bg-selection disabled:opacity-40"
                  >
                    <Icon name="edit" size={16} />
                  </button>
                  <button
                    type="button"
                    aria-label={`Delete ${entry.name}`}
                    disabled={busy}
                    onClick={() => {
                      setError(null);
                      setDeleting(entry);
                    }}
                    className="grid size-9 place-items-center rounded-pill hover:bg-selection disabled:opacity-40"
                  >
                    <Icon name="trash" size={16} />
                  </button>
                </div>
                {shown !== null ? (
                  <code data-testid="vault-revealed" className="break-all rounded-row bg-fill px-2 py-1 text-small">
                    {shown}
                  </code>
                ) : (
                  <span aria-hidden className="text-meta text-muted-text">
                    ••••••••
                  </span>
                )}
              </li>
            );
          })}
        </ul>
      )}
      <p className="text-meta text-muted-text">The values are kept encrypted on the computer. Revealing one asks for your passkey each time.</p>
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(open) => {
          if (!open) setDeleting(null);
        }}
        title={`Delete ${deleting?.name ?? "this entry"}?`}
        description="Monos can no longer use it. This cannot be undone."
        confirmLabel="Delete"
        destructive
        busy={busy}
        error={deleting ? error : null}
        onConfirm={() => void confirmDelete()}
      />
    </div>
  );
}

function VaultForm({ entry, busy, onCancel, onSave }: { entry: VaultEntry | null; busy: boolean; onCancel: () => void; onSave: (draft: Draft) => void }) {
  const [draft, setDraft] = useState<Draft>(entry ? { name: entry.name, value: "", origin: entry.origin ?? "", username: entry.username ?? "", note: entry.note ?? "" } : EMPTY_DRAFT);
  const set = (key: keyof Draft) => (event: { target: { value: string } }) => setDraft((current) => ({ ...current, [key]: event.target.value }));
  const valueBytes = new TextEncoder().encode(draft.value).length;
  const valueError = valueBytes > MAX_VALUE_BYTES ? `At most ${MAX_VALUE_BYTES} bytes.` : null;
  const name = draft.name.trim();
  const valid = name.length > 0 && name.length <= 120 && !valueError && (entry !== null || draft.value.length > 0);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (valid) onSave(draft);
  };
  return (
    <form aria-label={entry ? `Edit ${entry.name}` : "Add an entry"} onSubmit={submit} className="flex flex-col gap-3 rounded-row border border-stroke p-3">
      <Field label="Name" value={draft.name} maxLength={120} required disabled={busy} onChange={set("name")} />
      <Field
        label="Value"
        type="password"
        autoComplete="off"
        value={draft.value}
        disabled={busy}
        error={valueError}
        hint={entry ? "Leave empty to keep the current value." : "A password, a one-time code secret, a recovery code or any other secret."}
        onChange={set("value")}
      />
      <Field
        label="Site (optional)"
        value={draft.origin}
        maxLength={512}
        placeholder="https://example.com"
        hint="Monos type the value only on this site. Without a site, no Mono can type it."
        disabled={busy}
        onChange={set("origin")}
      />
      <Field label="Username (optional)" value={draft.username} maxLength={512} autoComplete="off" disabled={busy} onChange={set("username")} />
      <Field
        label="Note (optional)"
        value={draft.note}
        maxLength={2000}
        hint="Every Mono can read the note: never put a secret or a recovery code in it."
        disabled={busy}
        onChange={set("note")}
      />
      <div className="flex flex-col-reverse gap-2 min-[40rem]:flex-row min-[40rem]:justify-end">
        <Button type="button" variant="ghost" disabled={busy} onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" disabled={busy || !valid} aria-busy={busy}>
          {entry ? "Save" : "Add"}
        </Button>
      </div>
    </form>
  );
}
