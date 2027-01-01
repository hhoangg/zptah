// Copied from src/features/files/model/markdownFileLinks.ts at ca73ac2b
// Adapted: the file reference rules, plus mobile/src/features/sessions/Markdown.tsx `inlineFileName`. Works on AST text, not on
// a remark tree. A minimal local path helper: swap for `@/lib/paths` when that lands.

export interface FileReference {
  path: string;
  line?: number;
  column?: number;
}

const LINE_SUFFIX = /(?::(\d{1,9})(?::(\d{1,9}))?|#L(\d{1,9})(?:C(\d{1,9}))?(?:-L?\d{1,9}(?:C\d{1,9})?)?)$/;
const KNOWN_NAMES = /^(dockerfile|makefile|gemfile|license|readme)$/i;

export function hasControl(text: string): boolean {
  for (let i = 0; i < text.length; i++) {
    if (text.charCodeAt(i) < 32) return true;
  }
  return false;
}

function decode(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

function looksLikeName(name: string): boolean {
  if (!name || !/^[\w%@+().~-]+$/.test(name)) return false;
  if (KNOWN_NAMES.test(name)) return true;
  const dot = name.lastIndexOf(".");
  if (dot <= 0 && !(dot === 0 && name.length > 1)) return false;
  return /^[a-z][a-z0-9+-]{0,11}$/i.test(name.slice(dot + 1));
}

const DRIVE_START = /^[a-z]:[\\/]/i;

// Characters that reorder how a name reads.
const BIDI = /[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/;

function isAbsolutePath(text: string): boolean {
  return (text.startsWith("/") && !text.startsWith("//")) || text.startsWith("~/") || DRIVE_START.test(text);
}

/** A name, a dot and a short extension that starts with a letter (`demo.mp4`, not `v2.0`). */
function hasExtension(name: string): boolean {
  const dot = name.lastIndexOf(".");
  return dot > 0 && name.slice(0, dot).trim() !== "" && /^[a-z][a-z0-9]{0,11}$/i.test(name.slice(dot + 1));
}

/**
 * Whether `value` (a `:12` or `#L12` suffix allowed) is ONE absolute path with whitespace in it that names a file with
 * an extension. Refused, because it reads as a command or as prose: a start that is not `/`, `~/` or a Windows drive,
 * or that is only the root and one name; a program (a first word in a `bin` or `sbin` folder, or one with its own
 * extension); a later word that is another path, a flag or a shell operator.
 *
 * The desktop applies the same rule (`is_spaced_file_path` in mentioned_file/mentions.rs): change both together.
 */
export function isSpacedFilePath(value: string): boolean {
  const text = value.replace(LINE_SUFFIX, "");
  if (!/\s/.test(text) || /^\s/.test(text) || hasControl(text) || text.length > 1024 || text.includes("://")) return false;
  const [first = "", ...rest] = text.split(/\s+/).filter(Boolean);
  if (!isAbsolutePath(first)) return false;
  // `/name` alone is more often a slash command than a folder.
  if (first.startsWith("/") && !first.slice(1).includes("/")) return false;
  if (first === "~/" || (DRIVE_START.test(first) && first.length === 3)) return false;
  const folders = first.split(/[/\\]/);
  const program = folders.at(-1) ?? "";
  const parent = folders.at(-2);
  if (parent === "bin" || parent === "sbin" || hasExtension(program)) return false;
  const otherArgument = (word: string) =>
    /^(?:[/|<>$]|~\/|\.\.?\/|2>|-.)/.test(word) || word === "&&" || word === ";" || DRIVE_START.test(word);
  if (rest.some(otherArgument)) return false;
  return hasExtension(text.split(/[/\\]/).at(-1) ?? "");
}

/**
 * A path (optionally with `:line[:column]` or `#L12`) naming a file, or null. Pure text
 * analysis: nothing is read and nothing is opened here. Whitespace is taken only in a link's
 * destination (`link`), or when the whole text is one path by [`isSpacedFilePath`].
 */
export function resolveFileReference(target: string, { link = false }: { link?: boolean } = {}): FileReference | null {
  let text = target.trim();
  if (!text || text.length > 1000 || hasControl(text)) return null;
  if (!link && /\s/.test(text) && !isSpacedFilePath(text)) return null;
  if (/^file:\/\//i.test(text)) text = decode(text.slice("file://".length).replace(/^localhost(?=\/)/i, ""));
  else if (/^[a-z][a-z0-9+.-]+:/i.test(text) && !/^[a-z]:[\\/]/i.test(text)) {
    // Another scheme (http:, mailto:, ...) or a bare `name:12` pair; the latter has a line suffix.
    if (!/^[^:/]+:\d+(?::\d+)?$/.test(text)) return null;
  } else text = decode(text);
  // After decoding, so `%E2%80%AE` is refused like the character itself.
  if (text.startsWith("//") || hasControl(text) || BIDI.test(text)) return null;
  let line: number | undefined;
  let column: number | undefined;
  const suffix = LINE_SUFFIX.exec(text);
  if (suffix) {
    line = Number(suffix[1] ?? suffix[3]);
    const col = suffix[2] ?? suffix[4];
    if (col) column = Number(col);
    text = text.slice(0, suffix.index);
  }
  const name = text.split(/[/\\]/).filter(Boolean).pop();
  // A link or an absolute path says it is a file: its name may hold spaces and any letters.
  if (!name || !(looksLikeName(name) || ((link || isAbsolutePath(text)) && hasExtension(name)))) return null;
  if (text.split(/[/\\]/).includes("..")) return null;
  const result: FileReference = { path: text };
  if (line !== undefined) result.line = line;
  if (column !== undefined) result.column = column;
  return result;
}

/** The file a code span names (one token, or one absolute path with spaces, ending in a file name), or null. */
export function inlineFileReference(value: string): FileReference | null {
  const text = value.trim();
  if (!text || text.length > (isAbsolutePath(text) ? 1000 : 240)) return null;
  if (/\s/.test(text) && !isSpacedFilePath(text)) return null;
  if (/^[a-z][a-z0-9+.-]+:\/\//i.test(text)) return null;
  return resolveFileReference(text);
}
