// Data hooks of the models feature over the link (architecture.md 6.x): the catalog, account usage,
// the debounced `session.configure` and the usage-limit actions. They need a `LinkProvider`.
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ModelCatalog, ResultOf, UsageLimit } from "@monoptah/protocol";
import { linkKey, useLinkMutation, useLinkQuery } from "@/data";
import { useLinkDesktopId } from "@/link";
import { validateUsageLimit } from "@/features/sessions/usageLimit";
import type { ModelSelection } from "./modelSettings";
import { buildModelSettingsParams } from "./params";

/** The desktop's `models.list`, for a project or a running session (`models.list` scopes by either). */
export function useModelCatalog(scope: { conversationId?: string; projectId?: string } = {}) {
  const params = useMemo(
    () => ({
      ...(scope.conversationId ? { conversationId: scope.conversationId } : {}),
      ...(scope.projectId ? { projectId: scope.projectId } : {}),
    }),
    [scope.conversationId, scope.projectId],
  );
  return useLinkQuery("models.list", params);
}

export type AccountUsageResult = ResultOf<"accounts.usage">;

export interface AccountUsage {
  accounts: AccountUsageResult["accounts"];
  loading: boolean;
  refreshing: boolean;
  error: string | null;
  /** A fresh probe from the provider (`refresh: true`, a control request). */
  refresh: () => void;
}

/** Usage meters of the claude and codex accounts. Other providers have none and never query. */
export function useAccountUsage(provider: string | undefined): AccountUsage {
  const enabled = provider === "claude" || provider === "codex";
  const desktopId = useLinkDesktopId();
  const queryClient = useQueryClient();
  const query = useLinkQuery("accounts.usage", { provider: enabled ? provider : "claude" }, { enabled });
  const refreshMutation = useLinkMutation("accounts.usage");
  const refresh = useCallback(() => {
    if (!enabled || refreshMutation.isPending) return;
    refreshMutation.mutate(
      { provider, refresh: true },
      { onSuccess: (result) => queryClient.setQueryData(linkKey(desktopId, "accounts.usage", { provider }), result) },
    );
  }, [enabled, provider, refreshMutation, queryClient, desktopId]);
  const failure = refreshMutation.error ?? query.error;
  return {
    accounts: enabled ? (query.data?.accounts ?? {}) : {},
    loading: enabled && query.isPending,
    refreshing: refreshMutation.isPending,
    error: enabled && failure ? "Usage unavailable" : null,
    refresh,
  };
}

/** Existing session changes go to the desktop after this quiet period (F-51). */
export const CONFIGURE_DEBOUNCE_MS = 400;

/** How long "Saved" stays up after the desktop took a change. */
export const SAVED_NOTICE_MS = 2000;

export type ConfigureStatus = "idle" | "saving" | "saved";

/** `models.list` of this session, in every scope (session, or session and project). */
function sessionCatalogs(desktopId: string, conversationId: string) {
  return {
    queryKey: ["link", desktopId, "models.list"],
    predicate: (query: { queryKey: readonly unknown[] }) => (query.queryKey[3] as { conversationId?: string } | undefined)?.conversationId === conversationId,
  };
}

/**
 * `session.configure` for a running session. `configure(selection)` replaces any pending call and
 * sends the latest selection after `CONFIGURE_DEBOUNCE_MS`; `flush` sends it now. The params come
 * from `buildModelSettingsParams`, so `full-access` can never be sent.
 *
 * A pick is never lost when the screen goes away (Back): the pending selection is sent on unmount, and
 * the cached `models.list` takes the pick at once, so reopening the screen shows it before the desktop
 * has answered. The cache is not touched through per-call `mutate` callbacks: TanStack Query drops those
 * once the component unmounts, which left the old catalog cached forever (`staleTime: Infinity`).
 * `status` is "saving" from the pick until the desktop took it, then "saved" for `SAVED_NOTICE_MS`.
 */
export function useSessionConfigure(conversationId: string | undefined, onError?: (message: string) => void) {
  const mutation = useLinkMutation("session.configure");
  const queryClient = useQueryClient();
  const desktopId = useLinkDesktopId();
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pending = useRef<ModelSelection | null>(null);
  // An account pick stays requested until it is sent, even when a later change replaces the selection.
  const pendingSwitch = useRef(false);
  const inFlight = useRef(0);
  const savedTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const mounted = useRef(true);
  const [status, setStatus] = useState<ConfigureStatus>("idle");
  // Refs keep `flush` stable across renders, so the unmount flush below only runs on unmount or when
  // the session changes.
  const sendRef = useRef(mutation.mutateAsync);
  const onErrorRef = useRef(onError);
  useEffect(() => {
    sendRef.current = mutation.mutateAsync;
    onErrorRef.current = onError;
  });

  const refreshCatalog = useCallback(() => {
    // The catalog is cached without refetching: read back what the desktop now runs (its account
    // included), so the next change starts from it and not from the old snapshot.
    void queryClient.invalidateQueries({ queryKey: ["link", desktopId, "models.list"] });
  }, [queryClient, desktopId]);

  const settle = useCallback(
    (ok: boolean) => {
      inFlight.current -= 1;
      // Read the desktop's state back only once the last pick settled: an earlier pick's refetch must
      // not overwrite the optimistic value of one still pending or in flight.
      if (inFlight.current === 0 && !pending.current) refreshCatalog();
      if (!mounted.current) return;
      if (!ok) {
        if (inFlight.current === 0 && !pending.current) setStatus("idle");
        return;
      }
      if (inFlight.current > 0 || pending.current) return;
      setStatus("saved");
      if (savedTimer.current) clearTimeout(savedTimer.current);
      savedTimer.current = setTimeout(() => setStatus("idle"), SAVED_NOTICE_MS);
    },
    [refreshCatalog],
  );

  const flush = useCallback(() => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    const next = pending.current;
    const switchAccount = pendingSwitch.current;
    pending.current = null;
    pendingSwitch.current = false;
    if (!next || !conversationId) return;
    inFlight.current += 1;
    // `mutateAsync` settles after the screen is gone too, unlike the callbacks of `mutate`.
    sendRef.current(buildModelSettingsParams(conversationId, next, switchAccount)).then(
      () => {
        settle(true);
      },
      (error: unknown) => {
        // The desktop kept its old model: `settle` puts the cached catalog back to what it reports.
        onErrorRef.current?.(error instanceof Error ? error.message : "Could not save.");
        settle(false);
      },
    );
  }, [conversationId, settle]);

  const configure = useCallback(
    (selection: ModelSelection, options: { switchAccount?: boolean } = {}) => {
      pending.current = selection;
      if (options.switchAccount) pendingSwitch.current = true;
      if (timer.current) clearTimeout(timer.current);
      timer.current = setTimeout(flush, CONFIGURE_DEBOUNCE_MS);
      if (conversationId) {
        // The pick is the catalog's current value from now on: a screen opened before the desktop
        // answers (or while it is slow) shows it and not the old model.
        queryClient.setQueriesData<ModelCatalog>(sessionCatalogs(desktopId, conversationId), (catalog) =>
          catalog
            ? {
                ...catalog,
                current: {
                  ...catalog.current,
                  // An account belongs to one provider: a pick of another harness without an account of
                  // its own must not keep showing the previous provider's account until the refetch.
                  ...(selection.harness !== catalog.current.harness ? { providerAccountId: undefined } : {}),
                  harness: selection.harness,
                  model: selection.model,
                  modelSettings: selection.modelSettings,
                  ...(selection.runtimeMode ? { runtimeMode: selection.runtimeMode } : {}),
                  ...(selection.providerAccountId ? { providerAccountId: selection.providerAccountId } : {}),
                },
              }
            : catalog,
        );
        if (savedTimer.current) clearTimeout(savedTimer.current);
        setStatus("saving");
      }
    },
    [flush, queryClient, desktopId, conversationId],
  );

  useEffect(() => {
    mounted.current = true;
    return () => {
      // A selection still waiting when the picker goes away is not lost.
      flush();
      mounted.current = false;
      if (savedTimer.current) clearTimeout(savedTimer.current);
    };
  }, [flush]);

  return { configure, flush, isPending: mutation.isPending, status };
}

/**
 * Resume and "resume at reset" of a session paused by a usage limit (F-55). `latest` is the newest
 * `usageLimit` of the watch frame; the state is validated against it before anything is sent.
 */
export function useUsageLimitActions(conversationId: string, latest: UsageLimit | null | undefined) {
  const resumeNow = useLinkMutation("session.resumeUsage");
  const resumeLater = useLinkMutation("session.resumeUsageAtReset");
  return {
    // `wake: true` only after the user confirmed the cost notice for a stopped cloud instance.
    resume: async (token: string, options: { wake?: boolean } = {}): Promise<void> => {
      const state = validateUsageLimit(latest, token, false);
      await resumeNow.mutateAsync({ conversationId, token: state.token, ...(options.wake ? { wake: true as const } : {}) });
    },
    resumeAtReset: async (token: string, enabled: boolean, options: { wake?: boolean } = {}): Promise<void> => {
      const state = validateUsageLimit(latest, token, true);
      await resumeLater.mutateAsync({ conversationId, token: state.token, enabled, ...(options.wake ? { wake: true as const } : {}) });
    },
  };
}
