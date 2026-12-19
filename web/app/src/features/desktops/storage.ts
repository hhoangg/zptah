// Small localStorage records of the desktop screens. Owner: WS-M (W-04, U-01). Keys use the `monoptah.`
// prefix; nothing sensitive is stored (desktop and device ids, a flag, an order).

const GRANT_PREFIX = "monoptah.desktops.grantRequested.";
const LAST_USED_KEY = "monoptah.desktops.lastUsed";
const LAST_USED_MAX = 50;

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Private mode or quota: the marker is only an optimisation, the grant request is idempotent.
  }
}

function grantKey(desktopId: string, deviceId: string): string {
  return `${GRANT_PREFIX}${desktopId}.${deviceId}`;
}

/** True when this device already asked for access to this desktop (so later opens skip the POST). */
export function wasGrantRequested(desktopId: string, deviceId: string): boolean {
  return read(grantKey(desktopId, deviceId)) === "1";
}

export function markGrantRequested(desktopId: string, deviceId: string): void {
  write(grantKey(desktopId, deviceId), "1");
}

/**
 * Grants this page revoked itself: the next connect must ask again, because the earlier "ok" of this load is stale.
 * Only this device's own pre-connect hook clears an entry, so revoking another device (a phone, from Settings) leaves
 * its entry until the page reloads. That is harmless: the set lives in memory for one page load and gains one short
 * string per revoke the person confirms with a passkey.
 */
const revokedHere = new Set<string>();

/**
 * Called after this browser revoked a device's grant (`revokeGrant`). Without it a screen opened in the same page load
 * skips the check, joins the relay of a desktop that has just dropped the device and waits out a handshake that is
 * never answered (30 s), instead of reading the 409 and showing "Access revoked" at once.
 */
export function noteGrantRevoked(desktopId: string, deviceId: string): void {
  revokedHere.add(`${desktopId}:${deviceId}`);
}

/** True from `noteGrantRevoked` until `clearGrantRevoked`: the next connect must ask the server again. */
export function wasGrantRevokedHere(desktopId: string, deviceId: string): boolean {
  return revokedHere.has(`${desktopId}:${deviceId}`);
}

/** The server answered the re-check (any definite answer): the stale "ok" of this load is replaced. */
export function clearGrantRevoked(desktopId: string, deviceId: string): void {
  revokedHere.delete(`${desktopId}:${deviceId}`);
}

/** Desktop ids, most recently opened first. */
export function readLastUsed(): string[] {
  const raw = read(LAST_USED_KEY);
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter((item): item is string => typeof item === "string") : [];
  } catch {
    return [];
  }
}

/** Moves a desktop to the front of the last-used order. */
export function touchLastUsed(desktopId: string): void {
  const next = [desktopId, ...readLastUsed().filter((id) => id !== desktopId)].slice(0, LAST_USED_MAX);
  write(LAST_USED_KEY, JSON.stringify(next));
}

/** Sorts by last use; desktops never opened keep their given order after the used ones. */
export function sortByLastUsed<T extends { id: string }>(items: readonly T[], order: readonly string[]): T[] {
  const rank = (id: string): number => {
    const index = order.indexOf(id);
    return index === -1 ? Number.MAX_SAFE_INTEGER : index;
  };
  return items
    .map((item, position) => ({ item, position }))
    .sort((a, b) => rank(a.item.id) - rank(b.item.id) || a.position - b.position)
    .map(({ item }) => item);
}
