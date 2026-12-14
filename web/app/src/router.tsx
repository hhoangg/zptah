import type { QueryClient } from "@tanstack/react-query";
import { createRouter, type RouterHistory } from "@tanstack/react-router";
import { trackScreens } from "@/features/bugReport/screen";
import { trackHistory } from "@/features/settings/historyLog";
import { queryClient } from "@/lib/queryClient";
import type { RouterContext } from "@/lib/routerContext";
import { RouteError } from "@/ui/RouteError";
import { routeTree } from "./routeTree.gen";

/** Builds the router; tests pass a memory history and their own query client. */
export function createAppRouter(options: { history?: RouterHistory; queryClient?: QueryClient } = {}) {
  const appRouter = createRouter({
    routeTree,
    history: options.history,
    context: { queryClient: options.queryClient ?? queryClient } satisfies RouterContext,
    defaultPreload: "intent",
    defaultErrorComponent: RouteError,
    scrollRestoration: true,
  });
  // One sessionStorage write per navigation: the settings exit button reads where the person came from.
  trackHistory(appRouter);
  // The bug report names the screen the person came from (a route pattern, never a URL).
  trackScreens(appRouter);
  return appRouter;
}

export const router = createAppRouter();

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}
