// Link allowlist of security.md section 8: https, http (shown with a warning), mailto and
// in-app /d/... paths. Everything else is plain text. The href is never decoded or
// rewritten before the check, and anything with whitespace, control, format or non-ASCII
// characters in it is never a URL (it can only be a local file), so scheme obfuscations cannot get through.
import { resolveFileReference } from "./fileLinks";

export type LinkTarget =
  | { kind: "external"; href: string; insecure: boolean }
  | { kind: "mailto"; href: string }
  | { kind: "internal"; href: string }
  | { kind: "file"; path: string; line?: number };

// ASCII graphic characters only: no space, no control, no Unicode (format, bidi, lookalikes).
const SAFE_CHARS = /^[\x21-\x7e]+$/;
const MAX_HREF = 2000;
// A Windows drive, not a one letter scheme.
const DRIVE_START = /^[a-z]:[\\/](?![\\/])/i;

/**
 * An in-app `/d/...` path as the browser will resolve it, or null. Resolving first catches the encoded dot
 * segments (`%2e%2e`, `.%2E`) that the URL parser treats as `..` and that would leave `/d/`.
 */
function internalPath(href: string): string | null {
  if (!href.startsWith("/d/") || href.includes("..") || href.includes("//")) return null;
  let url: URL;
  try {
    url = new URL(href, "https://app.invalid");
  } catch {
    return null;
  }
  if (url.origin !== "https://app.invalid" || !url.pathname.startsWith("/d/")) return null;
  // Encoded separators or dots stay in the path as text: refuse them rather than decode.
  if (/%(2e|2f|5c)/i.test(url.pathname)) return null;
  if (url.pathname.split("/").some((segment) => segment === "." || segment === "..")) return null;
  return `${url.pathname}${url.search}${url.hash}`;
}

// What a file name may hold and a URL may not: spaces and letters of any script. Never a control, format (bidi) or
// private use character.
const UNSAFE_IN_PATH = /[\p{Cc}\p{Cf}\p{Co}\p{Cn}\p{Cs}\p{Zl}\p{Zp}]/u;

/**
 * A destination with spaces or non-ASCII characters (`<My Films/demo.mp4>`) can only be a local file: no scheme, no
 * network path, and never a navigation, whatever it starts with.
 */
function spacedFileLink(href: string): LinkTarget | null {
  if (href !== href.trim() || href.startsWith("//") || UNSAFE_IN_PATH.test(href)) return null;
  // Only a Windows drive path holds backslashes and a colon.
  const drive = DRIVE_START.test(href);
  if (!drive && href.includes("\\")) return null;
  const file = resolveFileReference(href, { link: true });
  return file && !file.path.slice(drive ? 2 : 0).includes(":") ? { kind: "file", ...file } : null;
}

export function classifyLink(rawHref: string): LinkTarget | null {
  if (rawHref.length === 0 || rawHref.length > MAX_HREF) return null;
  const href = rawHref;
  if (!SAFE_CHARS.test(href) || DRIVE_START.test(href)) return spacedFileLink(href);
  if (href.includes("\\")) return null;
  // Protocol-relative and scheme-less network paths.
  if (href.startsWith("//")) return null;

  if (href.startsWith("/")) {
    const internal = internalPath(href);
    if (internal) return { kind: "internal", href: internal };
    // An absolute file path such as /home/me/app.ts:12 is a file link, never a navigation.
    const file = resolveFileReference(href, { link: true });
    return file ? { kind: "file", ...file } : null;
  }

  const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(href);
  if (!scheme || /^[^:/]+:\d+(?::\d+)?$/.test(href)) {
    // No scheme: a workspace-relative file reference or nothing.
    const file = resolveFileReference(href, { link: true });
    return file ? { kind: "file", ...file } : null;
  }
  const name = (scheme[1] ?? "").toLowerCase();
  if (name === "file") {
    const file = resolveFileReference(href, { link: true });
    return file ? { kind: "file", ...file } : null;
  }
  if (name === "https" || name === "http") {
    if (!/^https?:\/\/[^/?#]+/i.test(href)) return null;
    let url: URL;
    try {
      url = new URL(href);
    } catch {
      return null;
    }
    if ((url.protocol !== "https:" && url.protocol !== "http:") || !url.hostname) return null;
    if (url.username || url.password) return null;
    return { kind: "external", href: url.href, insecure: url.protocol === "http:" };
  }
  if (name === "mailto") {
    if (!/^mailto:[^/\s?#]+/i.test(href)) return null;
    try {
      const url = new URL(href);
      if (url.protocol !== "mailto:") return null;
      return { kind: "mailto", href: url.href };
    } catch {
      return null;
    }
  }
  return null;
}
