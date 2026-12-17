// The live demo of the landing page (web/landing embeds it in an iframe at /demo/). The real web app and router
// run against the in-browser MockDesktop of the dev preview, dressed and scripted by demoWorld.ts. No account, no
// relay, no network: the accounts API is the mock transport, the desktop link is an InMemoryRelay, and any other
// fetch is refused. Built only by vite.demo.config.ts, never by `vite build` (the app's dist).
import "@/trusted-types-init";
import { QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider, createMemoryHistory } from "@tanstack/react-router";
import { MotionConfig } from "motion/react";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { installMockApi } from "@/features/accounts/mock";
import { pickerSeenKey } from "@/features/settings/desktopLink";
import "@/styles/index.css";
import { fingerprint } from "@monoptah/mock-desktop";
import { base64UrlEncode } from "@/link/base64url.ts";
import { DESKTOP_ID, DEVICE_ID, connectMockDesktop } from "../sessions/dev/mockLink";
import { DEMO_MONO, DEMO_PROJECT, crewMonoId, dressHandlers, scriptReplies, seedDemo } from "./demoWorld";

// The demo must never talk to a server: only same-origin static files (lazy chunks) may load.
const realFetch = window.fetch.bind(window);
window.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
  const url = new URL(input instanceof Request ? input.url : String(input), window.location.href);
  if (url.origin !== window.location.origin || url.pathname.startsWith("/api")) return Promise.reject(new TypeError("The demo is offline"));
  return realFetch(input, init);
}) as typeof fetch;

const params = new URLSearchParams(window.location.search);
/** Tells the landing page (same origin only) that something happened, so its Monos can react. */
function tellParent(event: string): void {
  if (window.parent !== window) window.parent.postMessage({ zptahDemoEvent: event }, window.location.origin);
}
localStorage.setItem(pickerSeenKey(DESKTOP_ID), "1");
sessionStorage.setItem("monoptah.mock.signedIn", "1");
const START: Record<string, string> = {
  home: `/d/${DESKTOP_ID}`,
  project: `/d/${DESKTOP_ID}/p/${DEMO_PROJECT}`,
  session: `/d/${DESKTOP_ID}/s/sess-local-1`,
  approval: `/d/${DESKTOP_ID}/s/sess-local-approval`,
  mono: `/d/${DESKTOP_ID}/monos/${DEMO_MONO}`,
  monos: `/d/${DESKTOP_ID}/monos`,
  new: `/d/${DESKTOP_ID}/p/${DEMO_PROJECT}/new`,
};

async function start() {
  // A device identity of this browser (IndexedDB, local only), bound to the demo device and with the demo desktop pinned,
  // so the settings pages show a connected desktop instead of "not connected".
  const [{ loadOrCreateDeviceKey, bindDeviceId, getDeviceKeyPair }, { checkPin, forgetPins }, { markGrantRequested }] = await Promise.all([import("@/link/keys"), import("@/link/pins"), import("@/features/desktops/storage")]);
  const info = await loadOrCreateDeviceKey();
  await bindDeviceId(DEVICE_ID, info.publicKey);
  const { desktop } = connectMockDesktop({
    autoAdvanceMs: 2500,
    name: "MacBook Pro",
    deviceKey: await getDeviceKeyPair(),
    seed: (d) => {
      seedDemo(d);
      dressHandlers(d.world);
      scriptReplies(d.world);
      // The landing page's Monos celebrate what happens in here (a message sent, an approval answered).
      const world = d.world;
      const send = world.send.bind(world);
      const answer = world.answerApproval.bind(world) as (c: string, r: string, decision: "allow" | "deny") => void;
      world.send = (conversationId, text, wake) => {
        tellParent("sent");
        return send(conversationId, text, wake);
      };
      (world as { answerApproval: (c: string, r: string, decision: "allow" | "deny") => void }).answerApproval = (c, r, decision) => {
        answer(c, r, decision);
        tellParent(decision === "deny" ? "denied" : "approved");
      };
    },
  });
  markGrantRequested(DESKTOP_ID, DEVICE_ID);
  // The demo desktop gets a new key on every load: drop the previous visit's pin first, or it would read as "changed".
  await forgetPins();
  await checkPin(DESKTOP_ID, desktop.publicKey, DEVICE_ID);
  // The signed-in mock account, with this one desktop (the stock mock lists made-up offline machines) and real-looking passkeys.
  installMockApi({
    prepare: (state) => {
      const now = Math.floor(Date.now() / 1000);
      state.desktops = [{ id: DESKTOP_ID, name: "MacBook Pro", color: "#7c5cff", online: true, pendingCount: 0, os: "macos", appVersion: "1.6.0", lastSeenAt: now, publicKey: base64UrlEncode(desktop.publicKey), fingerprint: fingerprint(desktop.publicKey) } as (typeof state.desktops)[number]];
      state.passkeys = state.passkeys.map((p, i) => ({ ...p, name: ["MacBook Pro Touch ID", "YubiKey 5C", "iPhone"][i] ?? p.name }));
      state.user = { ...state.user, handle: "alex", displayName: "Alex" };
    },
  });

  const { useAppearance } = await import("@/lib/appearance");
  // The bright zptah OS landing frames the demo in light mode (`?theme=light`); dark is the default.
  useAppearance.getState().setAppearance(params.get("theme") === "light" ? "light" : "dark");
  await Promise.all([
    import("@/features/cloud/register"),
    import("@/features/desktops/register"),
    import("@/features/layout/register"),
    import("@/features/monos/register"),
    import("@/features/settings/register"),
  ]);
  const [{ createAppRouter }, { queryClient }, { Toaster }] = await Promise.all([import("@/router"), import("@/lib/queryClient"), import("@/ui/sonner")]);
  // `?mono=tess` (or `{zptahDemo: "mono", mono: "tess"}`) opens the chat of that crew Mono instead of Scout.
  const target = (to: string, mono: unknown) => {
    const crew = typeof mono === "string" ? crewMonoId(mono) : null;
    return to === "mono" && crew ? `/d/${DESKTOP_ID}/monos/${crew}` : START[to];
  };
  const history = createMemoryHistory({ initialEntries: [target(params.get("to") ?? "", params.get("mono")) ?? START["project"]!] });
  const router = createAppRouter({ history });
  // The landing page's buttons ("Open a Mono", "Approve a card") navigate the demo through postMessage.
  window.addEventListener("message", (event) => {
    if (event.origin !== window.location.origin || typeof event.data !== "object" || event.data === null) return;
    const { zptahDemo: to, mono } = event.data as { zptahDemo?: unknown; mono?: unknown };
    const path = typeof to === "string" ? target(to, mono) : undefined;
    if (path) void router.navigate({ to: path });
  });
  // Tell the landing page the demo listens now, so a scene picked while it was loading is not lost.
  if (window.parent !== window) window.parent.postMessage({ zptahDemoReady: true }, window.location.origin);
  const container = document.getElementById("root");
  if (!container) throw new Error("Missing #root element");
  createRoot(container).render(
    <StrictMode>
      <MotionConfig reducedMotion="user">
        <QueryClientProvider client={queryClient}>
          <RouterProvider router={router} />
          <Toaster />
        </QueryClientProvider>
      </MotionConfig>
    </StrictMode>,
  );
}

void start();
