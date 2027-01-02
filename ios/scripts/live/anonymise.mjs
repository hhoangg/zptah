// Turns captured JSON into fixtures: the same id, path or time always becomes the same made-up one, in order of
// appearance, so references between samples stay intact and nothing of the machine is left.
const UUID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi;
const HEX = /\b[0-9a-f]{16,}\b/gi;

export function anonymise(samples, { tmp, project }) {
  const names = new Map();
  const stable = (kind, value) => {
    const key = `${kind}:${value}`;
    if (!names.has(key)) names.set(key, [...names.keys()].filter((k) => k.startsWith(`${kind}:`)).length + 1);
    return names.get(key);
  };
  const text = (value) =>
    value
      .replaceAll(project, "/home/example/example-site")
      .replaceAll(tmp, "/home/example")
      // A project id is its encoded path.
      .replaceAll(encodeURIComponent(tmp), "%2Fhome%2Fexample")
      .replace(/ask-\d+-/g, "ask-1-")
      .replace(/<local_time>[^<]*<\/local_time>/g, "<local_time>Friday 1 January 2027, 08:00</local_time>")
      .replace(UUID, (id) => `00000000-0000-4000-8000-${String(stable("uuid", id.toLowerCase())).padStart(12, "0")}`)
      .replace(HEX, (id) => String(stable("hex", id.toLowerCase())).padStart(id.length, "0"));
  const now = Date.now();
  const number = (value) => {
    // Times of this run, in milliseconds or seconds, move to one fixed day and keep their distance.
    if (Math.abs(value - now) < 86_400_000) return 1_800_000_000_000 + Math.round((value - now) / 1000) * 1000;
    if (Math.abs(value - now / 1000) < 86_400) return 1_800_000_000 + Math.round(value - now / 1000);
    return value;
  };
  const walk = (value) => {
    if (typeof value === "string") return text(value);
    if (typeof value === "number") return number(value);
    if (Array.isArray(value)) return value.map(walk);
    if (value && typeof value === "object") return Object.fromEntries(Object.entries(value).map(([key, item]) => [text(key), walk(item)]));
    return value;
  };
  return walk(samples);
}
