// The screen the person was on before they opened the bug report: the pattern of its route (`/d/$desktopId/...`),
// never the URL, so no id or token reaches a report.
import type { AnyRouter } from "@tanstack/react-router";

const REPORT_ROUTE = "/d/$desktopId/report-bug";
let last = "";

/** Starts remembering the last route that is not the report screen itself. */
export function trackScreens(router: AnyRouter): void {
  router.subscribe("onResolved", () => {
    const id = router.state.matches.at(-1)?.routeId;
    if (id && id !== REPORT_ROUTE) last = id;
  });
}

export function lastScreen(): string {
  return last;
}
