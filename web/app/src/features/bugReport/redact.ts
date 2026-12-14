// Removes what must not leave the browser from bug-report text: tokens, URL userinfo and secret query values,
// e-mail addresses and the user's home folder. The native app has the same rules in Rust
// (crates/monocode-core/src/bug_report.rs, `scrub`); both run the same vectors from redaction-vectors.json.
const MASK = "[redacted]";
const PREFIXES = ["github_pat_", "ghp_", "gho_", "ghs_", "ghu_", "glpat-", "sk-ant-", "dckr_pat_", "dckr_oat_", "xoxb-"];
const PREFIX_TOKEN = new RegExp(`(?:${PREFIXES.map((p) => p.replace(/[-_]/g, "\\$&")).join("|")})[A-Za-z0-9_.-]*`, "g");
const BEARER = /\b(bearer\s+)[A-Za-z0-9._~+/=-]+/gi;
const USERINFO = /(:\/\/)[^\s/@]+:[^\s/@]+@/g;
const JSON_SECRET = /("[^"]*(?:token|secret|password|passwd|api_?key)[^"]*"\s*:\s*)"(?:[^"\\]|\\.)*"/gi;
const ASSIGNMENT = /\b([A-Za-z0-9_]*(?:TOKEN|SECRET|PASSWORD|PASSWD|API_KEY)[A-Za-z0-9_]*\s*=\s*)[^\s"']+/gi;
const SECRET_QUERY = /([?&][A-Za-z0-9_-]*(?:token|key|code|ticket|secret|passw(?:or)?d|auth|invite|sig)[A-Za-z0-9_-]*=)[^&\s#]+/gi;
const EMAIL = /[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/g;
const HOME = /(?:\/Users\/|\/home\/|[A-Za-z]:[\\/]+Users[\\/]+)[^/\\\s"]+/g;

export function redact(text: string): string {
  return text
    .replace(USERINFO, `$1${MASK}@`)
    .replace(BEARER, `$1${MASK}`)
    .replace(JSON_SECRET, `$1"${MASK}"`)
    .replace(ASSIGNMENT, `$1${MASK}`)
    .replace(SECRET_QUERY, `$1${MASK}`)
    .replace(PREFIX_TOKEN, MASK)
    .replace(EMAIL, MASK)
    .replace(HOME, "~");
}
