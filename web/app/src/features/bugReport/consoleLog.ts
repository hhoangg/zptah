// A short in-memory record of what went wrong in this tab: console errors and warnings, uncaught errors and
// unhandled promise rejections. It is redacted when written, so nothing secret is ever held for a report, and it
// is never stored or sent anywhere by itself. The bug-report screen reads it when the person asks to include it.
import { redact } from "./redact";

const MAX_LINES = 50;
const MAX_LINE_LENGTH = 400;

const lines: string[] = [];
let installed = false;

function record(level: string, parts: readonly unknown[]): void {
  const text = parts.map((part) => (part instanceof Error ? `${part.name}: ${part.message}` : typeof part === "string" ? part : safeJson(part))).join(" ");
  lines.push(`${new Date().toISOString()} ${level} ${redact(text).slice(0, MAX_LINE_LENGTH)}`);
  if (lines.length > MAX_LINES) lines.splice(0, lines.length - MAX_LINES);
}

function safeJson(value: unknown): string {
  try {
    return JSON.stringify(value) ?? String(value);
  } catch {
    return String(value);
  }
}

/** Starts recording and returns the function that stops it. Safe to call twice. */
export function installConsoleLog(target: Window & typeof globalThis = window): () => void {
  if (installed) return () => {};
  installed = true;
  const restore: Array<() => void> = [];
  for (const level of ["error", "warn"] as const) {
    const original = target.console[level];
    target.console[level] = (...args: unknown[]) => {
      record(level.toUpperCase(), args);
      original.apply(target.console, args);
    };
    restore.push(() => {
      target.console[level] = original;
    });
  }
  const onError = (event: ErrorEvent) => record("ERROR", [event.message || "Uncaught error"]);
  const onRejection = (event: PromiseRejectionEvent) => record("ERROR", ["Unhandled rejection:", event.reason]);
  target.addEventListener("error", onError);
  target.addEventListener("unhandledrejection", onRejection);
  return () => {
    for (const undo of restore) undo();
    target.removeEventListener("error", onError);
    target.removeEventListener("unhandledrejection", onRejection);
    installed = false;
  };
}

/** The recorded lines, oldest first, as text. */
export function recentLogText(): string {
  return lines.join("\n");
}

/** For tests. */
export function clearConsoleLog(): void {
  lines.length = 0;
}
