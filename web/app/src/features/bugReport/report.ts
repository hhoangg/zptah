// Builds one redacted bug report and turns it into the two things the screen sends it with: a prefilled GitHub
// issue URL and a message for a Mono's chat. Same shape as the native app's `bug_report.rs`. Everything returned
// is already redacted, so a caller cannot forget to.
import { redact } from "./redact";

export const ISSUES_URL = "https://github.com/hhoangg/zptah/issues/new";
export const PUBLIC_WARNING = "GitHub issues on hhoangg/zptah are public. Check the report for anything private (project names, file paths, customer data) before you submit.";
export const MAX_LOG_CHARS = 6 * 1024;
const MAX_URL_CHARS = 6_500;

export interface ReportInput {
  /** What the person typed. */
  description: string;
  /** The desktop's app version, if known. */
  desktopVersion?: string | null;
  /** The route pattern the person was on, never a URL with ids. */
  screen: string;
  userAgent: string;
  /** Recent console errors, oldest first. */
  logs: string;
}

export interface BugReport {
  title: string;
  markdown: string;
  monoMessage: string;
  githubUrl: string;
}

const oneLine = (text: string) => text.split(/\s+/).filter(Boolean).join(" ");

/** The last `max` characters, starting at a line start when one is close. */
function tail(text: string, max: number): string {
  if (text.length <= max) return text;
  const cut = text.slice(text.length - max);
  const newline = cut.indexOf("\n");
  return newline >= 0 && newline + 1 < cut.length ? cut.slice(newline + 1) : cut;
}

export function buildReport(input: ReportInput): BugReport {
  const description = redact(input.description).trim();
  const screen = oneLine(redact(input.screen));
  const agent = oneLine(redact(input.userAgent));
  const desktop = input.desktopVersion ? oneLine(redact(input.desktopVersion)) : "";
  const logs = tail(redact(input.logs), MAX_LOG_CHARS);

  const first = description.split("\n")[0]?.trim() ?? "";
  const title = `[Bug] ${(first || "Bug report").slice(0, 80)}`;

  let markdown = `${description || "(not given)"}\n\n**App:** zptah web (PWA)\n**Browser:** ${agent || "(not given)"}\n`;
  if (desktop) markdown += `**Desktop version:** ${desktop}\n`;
  if (screen) markdown += `**Screen:** ${screen}\n`;
  if (logs) markdown += `\n**Recent errors**\n\`\`\`text\n${logs}\n\`\`\`\n`;

  const monoMessage = `I hit a bug in the zptah web app. Please find the cause in the code and fix it, or tell me what is needed to reproduce it.\n\n${markdown}`;

  const issueUrl = (logText: string): string => {
    const url = new URL(ISSUES_URL);
    url.searchParams.set("template", "bug_report.yml");
    url.searchParams.set("title", title);
    if (desktop) url.searchParams.set("version", `web (desktop ${desktop})`);
    else url.searchParams.set("version", "web");
    url.searchParams.set("os-version", agent);
    url.searchParams.set("actual", description);
    const context = [screen ? `Screen: ${screen}` : "", logText].filter(Boolean).join("\n");
    if (context) url.searchParams.set("logs", context);
    return url.toString();
  };
  let shown = logs;
  let githubUrl = issueUrl(shown);
  while (githubUrl.length > MAX_URL_CHARS && shown.length > 0) {
    shown = tail(shown, Math.floor(shown.length / 2));
    githubUrl = issueUrl(shown);
  }
  return { title, markdown, monoMessage, githubUrl };
}
