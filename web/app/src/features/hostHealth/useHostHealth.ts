// The desktop's health, polled only while the capability is advertised and the page is visible (the relay carries one
// small request every few seconds, and the desktop reads the machine at most every few seconds however many ask).
import { useLinkQuery } from "@/data";
import { useCapability } from "@/version/capabilities";
import { HEALTH_POLL_MS } from "./model";

function whileVisible(): number | false {
  return typeof document === "undefined" || document.visibilityState === "visible" ? HEALTH_POLL_MS : false;
}

export function useHostHealth() {
  const enabled = useCapability("hostHealth");
  const query = useLinkQuery("host.health", {}, { enabled, refetchInterval: whileVisible });
  return { enabled, ...query };
}
