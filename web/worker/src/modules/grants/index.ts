import { defineModule } from "../define.ts";
import { consumeApproveTicket, consumeMonoBrowserTicket, createApproveTicket, consumeMonoResetTicket, createMonoBrowserTicket, consumeSelectionTicket, consumeTerminalTicket, createMonoResetTicket, createSelectionTicket, createTerminalTicket, desktopGrantState, desktopGrants, listGrants, putGrant, requestGrant } from "./handlers.ts";

/** Routes of the `grants` module (R-04, R-15): the web side and the desktop token side of the grant state machine. */
export const routes = defineModule("grants", {
  "POST /api/desktops/:id/grants": requestGrant,
  "GET /api/desktops/:id/grants": listGrants,
  "PUT /api/desktops/:id/grants/:deviceId": putGrant,
  "POST /api/desktops/:id/grants/:deviceId/selection-ticket": createSelectionTicket,
  "POST /api/desktops/:id/grants/:deviceId/terminal-ticket": createTerminalTicket,
  "POST /api/desktops/:id/grants/:deviceId/mono-reset-ticket": createMonoResetTicket,
  "POST /api/desktops/:id/grants/:deviceId/mono-browser-ticket": createMonoBrowserTicket,
  "POST /api/desktops/:id/grants/:deviceId/approve-ticket": createApproveTicket,
  "GET /api/desktop/grants": desktopGrants,
  "POST /api/desktop/grants/:deviceId/selection-ticket": consumeSelectionTicket,
  "POST /api/desktop/grants/:deviceId/terminal-ticket": consumeTerminalTicket,
  "POST /api/desktop/grants/:deviceId/mono-reset-ticket": consumeMonoResetTicket,
  "POST /api/desktop/grants/:deviceId/mono-browser-ticket": consumeMonoBrowserTicket,
  "POST /api/desktop/grants/:deviceId/approve-ticket": consumeApproveTicket,
  "POST /api/desktop/grants/:deviceId/state": desktopGrantState,
});
