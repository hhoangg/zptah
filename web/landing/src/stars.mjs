// The GitHub star count shown on the header button. The page cannot fetch it in the browser (the CSP allows no other
// origin), so the build asks GitHub once. Any failure means "unknown" and the button is drawn without a number.

const REPO_API = 'https://api.github.com/repos/hhoangg/zptah';

/** `1234` -> `1.2k`, `999` -> `999`. Anything that is not a non-negative integer gives an empty string. */
export function formatStars(n) {
  if (!Number.isInteger(n) || n < 0) return '';
  if (n < 1000) return String(n);
  return `${(Math.floor(n / 100) / 10).toFixed(1).replace(/\.0$/, '')}k`;
}

/** The star count of the repository, or `null` on any problem (offline, rate limit, timeout, odd payload). Never throws. */
export async function fetchStars({ timeoutMs = 3000, fetchImpl = globalThis.fetch } = {}) {
  try {
    const res = await fetchImpl(REPO_API, {
      headers: { accept: 'application/vnd.github+json', 'user-agent': 'zptah-landing-build' },
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (!res.ok) return null;
    const n = (await res.json()).stargazers_count;
    return Number.isInteger(n) && n >= 0 ? n : null;
  } catch {
    return null;
  }
}
