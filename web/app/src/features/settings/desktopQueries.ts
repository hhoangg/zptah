// Query options of the per-desktop settings. Keys sit under `["settings", "desktop", id]` so they
// never clash with the data layer keys of W-05 (`["link", id, ...]`); the link is passed in because
// it comes from the registry of desktopLink.ts.
import { queryOptions } from "@tanstack/react-query";
import { DesktopLinkError, type DesktopLink } from "./desktopLink";

/** The desktop answers `busy` when its per-session read budget is full: the settings page itself asks for several things at once. */
const MAX_BUSY_RETRIES = 4;

/** `busy` means "try again", so a settings read waits and asks again instead of leaving an error on screen. Every other failure stays final. */
export const retryWhenBusy = (failureCount: number, error: unknown): boolean => error instanceof DesktopLinkError && error.code === "busy" && failureCount < MAX_BUSY_RETRIES;

/** 500 ms, 1 s, 2 s, 4 s. */
export const busyRetryDelay = (failureCount: number): number => 500 * 2 ** failureCount;

export const selectionQuery = (desktopId: string, link: DesktopLink) =>
  queryOptions({
    queryKey: ["settings", "desktop", desktopId, "selection"] as const,
    queryFn: () => link.call("device.selection", {}),
    staleTime: 0,
    retry: retryWhenBusy,
    retryDelay: busyRetryDelay,
  });

export const workspaceQuery = (desktopId: string, link: DesktopLink) =>
  queryOptions({
    queryKey: ["settings", "desktop", desktopId, "workspace"] as const,
    queryFn: () => link.call("workspace.list", {}),
    staleTime: 0,
    retry: retryWhenBusy,
    retryDelay: busyRetryDelay,
  });

export const updateStatusQuery = (desktopId: string, link: DesktopLink) =>
  queryOptions({
    queryKey: ["settings", "desktop", desktopId, "update"] as const,
    queryFn: () => link.call("desktop.updateStatus", {}),
    staleTime: 0,
    retry: retryWhenBusy,
    retryDelay: busyRetryDelay,
  });

/** Settings > Cloud of the desktop (`cloudSettings.get`): never holds a token. */
export const cloudSettingsQuery = (desktopId: string, link: DesktopLink) =>
  queryOptions({
    queryKey: ["settings", "desktop", desktopId, "cloud"] as const,
    queryFn: () => link.call("cloudSettings.get", {}),
    staleTime: 0,
    retry: retryWhenBusy,
    retryDelay: busyRetryDelay,
  });
