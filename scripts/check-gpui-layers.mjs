#!/usr/bin/env node
// Layer checker for the monocode-gpui split (spec: docs/superpowers/specs/2026-12-05-split-monocode-gpui.md,
// phase 1b). It attributes every .rs file to its top-level module, finds references to other
// top-level modules (`crate::x`, `crate::{x, y::z}`, `super::x` at crate level, `crate::<root item>`),
// and fails on references that point from a lower crate layer to a higher one unless they are in
// the baseline of crates/monocode-gpui/layers.json. Two passes: production code and all code.
//
// Usage: node scripts/check-gpui-layers.mjs [--update [--allow-new]] [--root DIR] [--config FILE]

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT_MODULE = "<root>";
const ROOT_ITEM_PREFIX = "root::";
const DEFAULT_CONFIG = path.join("crates", "monocode-gpui", "layers.json");

const FIX_RULES =
  "fix (spec 'How the cycles are broken'): 1) move the data down to the lowest crate every user can see " +
  "and re-export it, 2) dispatch an action defined in a lower crate, 3) a small trait or Global " +
  "installed by the higher crate. Do not add a baseline entry.";

// ---------------------------------------------------------------------------
// Source text helpers

const IDENT_CHAR = /[A-Za-z0-9_]/;

/** Blank comments and string/char literals, keeping every offset and newline. */
export function sanitize(src) {
  const out = src.split("");
  const n = src.length;
  const blank = (from, to) => {
    for (let k = from; k < to && k < n; k++) {
      if (out[k] !== "\n" && out[k] !== "\r") out[k] = " ";
    }
  };
  let i = 0;
  while (i < n) {
    const c = src[i];
    const next = src[i + 1];
    if (c === "/" && next === "/") {
      let j = i;
      while (j < n && src[j] !== "\n") j++;
      blank(i, j);
      i = j;
    } else if (c === "/" && next === "*") {
      let depth = 1;
      let j = i + 2;
      while (j < n && depth > 0) {
        if (src[j] === "/" && src[j + 1] === "*") {
          depth++;
          j += 2;
        } else if (src[j] === "*" && src[j + 1] === "/") {
          depth--;
          j += 2;
        } else j++;
      }
      blank(i, j);
      i = j;
    } else if ((c === "r" || c === "b") && (i === 0 || !IDENT_CHAR.test(src[i - 1])) && rawStringAt(src, i)) {
      const { end } = rawStringAt(src, i);
      blank(i, end);
      i = end;
    } else if (c === '"') {
      let j = i + 1;
      while (j < n && src[j] !== '"') j += src[j] === "\\" ? 2 : 1;
      blank(i, j + 1);
      i = j + 1;
    } else if (c === "'") {
      const end = charLiteralEnd(src, i);
      if (end > 0) {
        blank(i, end);
        i = end;
      } else i++;
    } else i++;
  }
  return out.join("");
}

function rawStringAt(src, i) {
  let j = i;
  if (src[j] === "b") j++;
  if (src[j] !== "r") return null;
  j++;
  let hashes = 0;
  while (src[j] === "#") {
    hashes++;
    j++;
  }
  if (src[j] !== '"') return null;
  const closer = '"' + "#".repeat(hashes);
  const close = src.indexOf(closer, j + 1);
  return { end: close < 0 ? src.length : close + closer.length };
}

/** End offset (exclusive) of a char literal starting at i, or -1 for a lifetime. */
function charLiteralEnd(src, i) {
  if (src[i + 1] === "\\") {
    const close = src.indexOf("'", i + 3);
    return close < 0 ? -1 : close + 1;
  }
  const cp = src.codePointAt(i + 1);
  if (cp === undefined) return -1;
  const len = cp > 0xffff ? 2 : 1;
  return src[i + 1 + len] === "'" ? i + 2 + len : -1;
}

function matchClose(text, open, openCh, closeCh) {
  let depth = 0;
  for (let k = open; k < text.length; k++) {
    if (text[k] === openCh) depth++;
    else if (text[k] === closeCh && --depth === 0) return k;
  }
  return text.length - 1;
}

// A cfg condition counts as test-only when it is `test` or `all(...)` with `test` among its
// top-level arguments (`all(test, feature = "x")`, `all(feature = "x", test)`). `any(test, ...)`
// (for example `any(test, feature = "test-support")`) also compiles in production builds that
// enable the feature, so it deliberately stays production.
export function isCfgTestCond(cond) {
  const c = cond.trim();
  if (c === "test") return true;
  const all = /^all\s*\(([\s\S]*)\)$/.exec(c);
  if (!all) return false;
  let depth = 0;
  let start = 0;
  const args = [];
  for (let k = 0; k <= all[1].length; k++) {
    const ch = all[1][k];
    if (ch === "(" || ch === "[" || ch === "{") depth++;
    else if (ch === ")" || ch === "]" || ch === "}") depth--;
    else if ((ch === "," && depth === 0) || k === all[1].length) {
      args.push(all[1].slice(start, k).trim());
      start = k + 1;
    }
  }
  return args.includes("test");
}

/** Is the text inside `#[ ... ]` a `cfg(<test-only condition>)`? */
function isCfgTestAttr(inner) {
  const m = /^\s*cfg\s*\(([\s\S]*)\)\s*$/.exec(inner);
  return !!m && isCfgTestCond(m[1]);
}

/** Blank every item annotated with #[cfg(test)] (sanitized text in, same length out). */
export function stripCfgTest(text) {
  const out = text.split("");
  const blank = (from, to) => {
    for (let k = from; k < to && k < out.length; k++) {
      if (out[k] !== "\n" && out[k] !== "\r") out[k] = " ";
    }
  };
  const attrRe = /#\s*\[\s*cfg\s*\(/g;
  let from = 0;
  for (;;) {
    attrRe.lastIndex = from;
    const m = attrRe.exec(text);
    if (!m) break;
    const start = m.index;
    const open = text.indexOf("[", start);
    const close = matchClose(text, open, "[", "]");
    from = close + 1;
    if (!isCfgTestAttr(text.slice(open + 1, close))) continue;
    let i = close + 1;
    // Skip further attributes on the same item.
    for (;;) {
      const rest = /^\s*#\s*\[/.exec(text.slice(i, i + 200));
      if (!rest) break;
      i = matchClose(text, text.indexOf("[", i), "[", "]") + 1;
    }
    // The item ends at `;` or at its `{...}` block. A struct field, enum variant or match arm
    // ends at its `,`, or just before the `}`/`)`/`]` that closes the enclosing list (not consumed).
    let depth = 0;
    let angle = 0;
    let end = text.length;
    for (let k = i; k < text.length; k++) {
      const ch = text[k];
      if (ch === "(" || ch === "[") depth++;
      else if (ch === ")" || ch === "]") {
        if (--depth < 0) {
          end = k;
          break;
        }
      } else if (ch === "<") angle++;
      else if (ch === ">" && text[k - 1] !== "-" && text[k - 1] !== "=") angle = Math.max(0, angle - 1);
      else if (depth === 0 && ch === ";") {
        end = k + 1;
        break;
      } else if (depth === 0 && ch === ",") {
        if (angle === 0) {
          end = k + 1;
          break;
        }
      } else if (depth === 0 && ch === "{") {
        end = matchClose(text, k, "{", "}") + 1;
        break;
      } else if (depth === 0 && ch === "}") {
        end = k;
        break;
      }
    }
    blank(start, end);
    from = Math.max(from, end);
  }
  return out.join("");
}

function lineStarts(text) {
  const starts = [0];
  for (let i = 0; i < text.length; i++) if (text[i] === "\n") starts.push(i + 1);
  return starts;
}

function lineOf(starts, offset) {
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid] <= offset) lo = mid;
    else hi = mid - 1;
  }
  return lo + 1;
}

// ---------------------------------------------------------------------------
// Reference extraction

/**
 * Parse the path segment starting at `pos` (just after `crate::` or `super::`).
 * Returns [{name, offset}] for the first identifier of the path or of each entry of a `{...}` group.
 */
function parseSegment(text, pos) {
  let i = pos;
  while (/\s/.test(text[i] ?? "")) i++;
  const first = (from) => {
    let j = from;
    while (/\s/.test(text[j] ?? "")) j++;
    const m = /^(?:r#)?([A-Za-z_]\w*)/.exec(text.slice(j, j + 128));
    return m ? { name: m[1], offset: j } : null;
  };
  if (text[i] !== "{") {
    const id = first(i);
    return id ? [id] : [];
  }
  const close = matchClose(text, i, "{", "}");
  const refs = [];
  let depth = 0;
  let entryStart = i + 1;
  const flush = (end) => {
    if (end > entryStart) {
      const id = first(entryStart);
      if (id && id.offset < end) refs.push(id);
    }
  };
  for (let k = i + 1; k < close; k++) {
    const ch = text[k];
    if (ch === "{" || ch === "(" || ch === "[") depth++;
    else if (ch === "}" || ch === ")" || ch === "]") depth--;
    else if (ch === "," && depth === 0) {
      flush(k);
      entryStart = k + 1;
    }
  }
  flush(close);
  return refs;
}

function inlineModRanges(text) {
  const ranges = [];
  const re = /\bmod\s+[A-Za-z_]\w*\s*\{/g;
  let m;
  while ((m = re.exec(text))) {
    const open = m.index + m[0].length - 1;
    ranges.push([open, matchClose(text, open, "{", "}")]);
  }
  return ranges;
}

/**
 * Extract references from sanitized (and optionally test-stripped) text.
 * `modPath` is the module path of the file below the crate root, e.g. ["a", "b"] for src/a/b.rs.
 * Returns [{name, offset}] with `name` the first identifier after crate::/super:: at crate level.
 */
export function extractRefs(text, modPath) {
  const refs = [];
  const re = /(?<![\w$])crate\s*::/g;
  let m;
  while ((m = re.exec(text))) refs.push(...parseSegment(text, m.index + m[0].length));
  const superRe = /(?<![\w$:])((?:super\s*::\s*)+)/g;
  let ranges = null;
  while ((m = superRe.exec(text))) {
    const hops = (m[1].match(/super/g) ?? []).length;
    ranges ??= inlineModRanges(text);
    const inline = ranges.filter(([a, b]) => a < m.index && m.index < b).length;
    if (hops === modPath.length + inline) refs.push(...parseSegment(text, m.index + m[0].length));
  }
  return refs;
}

/** Items declared at the top level of the crate root (fn, struct, ..., actions!, macro_rules!). */
export function rootItemsOf(text) {
  const flat = text.split("");
  let depth = 0;
  for (let i = 0; i < flat.length; i++) {
    const ch = flat[i];
    if (ch === "{") {
      depth++;
    } else if (ch === "}") {
      depth--;
    } else if (depth > 0 && ch !== "\n") flat[i] = " ";
  }
  const top = flat.join("");
  const names = new Set();
  const kw =
    /(?<![\w$])(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:async|unsafe|const|extern)\s+)*(?:fn|struct|enum|static|const|type|trait|union)\s+(?:mut\s+)?([A-Za-z_]\w*)/g;
  let m;
  while ((m = kw.exec(top))) names.add(m[1]);
  const mac = /macro_rules!\s*([A-Za-z_]\w*)/g;
  while ((m = mac.exec(top))) names.add(m[1]);
  const actions = /(?<![\w$])actions!\s*\(\s*[A-Za-z_]\w*\s*,\s*\[([^\]]*)\]/g;
  while ((m = actions.exec(text))) {
    for (const part of m[1].split(",")) {
      const id = /([A-Za-z_]\w*)\s*$/.exec(part.trim());
      if (id) names.add(id[1]);
    }
  }
  return names;
}

// ---------------------------------------------------------------------------
// Scanning

function toPosix(p) {
  return p.split(path.sep).join("/");
}

function walkRs(dir) {
  const found = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) found.push(...walkRs(full));
    else if (entry.isFile() && entry.name.endsWith(".rs")) found.push(full);
  }
  return found.sort();
}

function crateRootFile(srcDir) {
  for (const name of ["lib.rs", "main.rs"]) {
    const p = path.join(srcDir, name);
    if (fs.existsSync(p)) return p;
  }
  return null;
}

function isTestPath(rel) {
  const parts = rel.split("/");
  const base = parts[parts.length - 1];
  return base.includes("test") || parts.slice(0, -1).includes("tests");
}

/** Default module path of a file below the crate root (no extension, `mod.rs` collapsed). */
function defaultModulePath(rel) {
  const parts = rel.split("/");
  const last = parts.pop().replace(/\.rs$/, "");
  if (last !== "mod") parts.push(last);
  return parts;
}

const MOD_DECL = /((?:#\s*\[[^\]]*\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*;/g;

/** `mod x;` declarations of a file: [{name, testGated, pathAttr}]. Offsets of clean and raw text match. */
function modDecls(f) {
  const decls = [];
  MOD_DECL.lastIndex = 0;
  let m;
  while ((m = MOD_DECL.exec(f.clean))) {
    let testGated = false;
    let pathAttr = null;
    for (const a of m[1].matchAll(/#\s*\[([^\]]*)\]/g)) {
      if (isCfgTestAttr(a[1])) testGated = true;
      if (/^\s*path\s*=/.test(a[1])) {
        const lit = /"([^"]*)"/.exec(f.raw.slice(m.index + a.index, m.index + a.index + a[0].length));
        if (lit) pathAttr = lit[1];
      }
    }
    decls.push({ name: m[2], testGated, pathAttr });
  }
  return decls;
}

/**
 * Resolve every `mod x;` of every file. Returns { files: Map<declared rel, {parent, name, testGated}> }.
 * `#[path = "..."]` is resolved relative to the declaring file's directory (the rule for non-inline mods).
 */
function resolveDecls(files) {
  const known = new Set(files.map((f) => f.rel));
  const declared = new Map();
  for (const f of files) {
    const parts = f.rel.split("/");
    const base = parts.pop();
    const isModFile = base === "mod.rs" || base === "lib.rs" || base === "main.rs";
    const dir = isModFile ? parts : [...parts, base.replace(/\.rs$/, "")];
    for (const d of modDecls(f)) {
      let cands;
      if (d.pathAttr) cands = [path.posix.normalize([...parts, d.pathAttr].join("/"))];
      else cands = [[...dir, `${d.name}.rs`].join("/"), [...dir, d.name, "mod.rs"].join("/")];
      const rel = cands.find((c) => known.has(c));
      if (rel) declared.set(rel, { parent: f.rel, name: d.name, testGated: d.testGated });
    }
  }
  return declared;
}

/** Relative paths (posix) of files only compiled under cfg(test), by name, dir or `#[cfg(test)] mod x;`. */
function findTestFiles(files, declared) {
  const testFiles = new Set();
  const testDirs = [];
  const mark = (rel) => {
    testFiles.add(rel);
    const parts = rel.split("/");
    const base = parts.pop();
    testDirs.push(base === "mod.rs" ? parts.join("/") + "/" : [...parts, base.replace(/\.rs$/, "")].join("/") + "/");
  };
  for (const f of files) {
    if (isTestPath(f.rel) || /^\s*#!\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/m.test(f.clean)) mark(f.rel);
  }
  for (const [rel, d] of declared) if (d.testGated) mark(rel);
  const isTest = (rel) => testFiles.has(rel) || testDirs.some((d) => rel.startsWith(d));
  return new Set(files.filter((f) => isTest(f.rel)).map((f) => f.rel));
}

/**
 * Scan one source root. Returns { modules: Set, refs: [{from, to, file, line, test}] } where
 * `test` marks references that exist only in test code (so the production pass drops them).
 */
export function scanRoot(srcDir, configRootItems = []) {
  const rootFile = crateRootFile(srcDir);
  const files = walkRs(srcDir)
    .filter((full) => full !== path.join(srcDir, "main.rs") || rootFile === full)
    .map((full) => {
      const rel = toPosix(path.relative(srcDir, full));
      const raw = fs.readFileSync(full, "utf8");
      return { full, rel, raw, clean: sanitize(raw) };
    });
  const rootRel = rootFile ? toPosix(path.relative(srcDir, rootFile)) : null;

  const modules = new Set();
  for (const f of files) {
    if (f.rel === rootRel) continue;
    modules.add(f.rel.split("/")[0].replace(/\.rs$/, ""));
  }
  const rootItems = new Set(configRootItems);
  const rootText = files.find((f) => f.rel === rootRel)?.clean;
  if (rootText) for (const name of rootItemsOf(rootText)) rootItems.add(name);

  const declared = resolveDecls(files);
  const testFiles = findTestFiles(files, declared);
  // Module path of a file below the crate root. A `#[path]` module takes its parent's module path
  // plus its declared name, so `super::` hop counts are right for files that sit elsewhere.
  const modPathOf = (rel) => {
    if (rel === rootRel) return [];
    const d = declared.get(rel);
    return d && d.parent !== rel ? [...modPathOf(d.parent), d.name] : defaultModulePath(rel);
  };
  const refs = [];
  for (const f of files) {
    const modPath = f.rel === rootRel ? [] : modPathOf(f.rel);
    // The source module is the declared one, so a `#[path]` file counts for the module that
    // declares it, wherever the file sits.
    const from = f.rel === rootRel ? ROOT_MODULE : modPath[0];
    const starts = lineStarts(f.clean);
    const collect = (text, test) => {
      const out = [];
      for (const { name, offset } of extractRefs(text, modPath)) {
        let to = null;
        if (modules.has(name)) to = name;
        else if (rootItems.has(name)) to = ROOT_ITEM_PREFIX + name;
        if (to === null || to === from) continue;
        out.push({ from, to, file: f.rel, line: lineOf(starts, offset), test, offset });
      }
      return out;
    };
    const all = collect(f.clean, true);
    if (testFiles.has(f.rel)) {
      refs.push(...all);
      continue;
    }
    // Offsets of references that survive cfg(test) stripping are production references.
    const prod = new Set(collect(stripCfgTest(f.clean), false).map((r) => r.offset));
    for (const r of all) refs.push({ ...r, test: !prod.has(r.offset) });
  }
  return { modules, rootItems, refs, rootRel };
}

// ---------------------------------------------------------------------------
// Config, evaluation

function isBackEdge(config, fromCrate, toCrate) {
  if (fromCrate === toCrate) return false;
  return !(config.layers.allowed[fromCrate] ?? []).includes(toCrate);
}

/** Collect all refs of all source roots. Returns { refs, modules } with refs from every root. */
export function scanAll(root, config) {
  const refs = [];
  const modules = new Set();
  for (const rel of config.sourceRoots) {
    const dir = path.join(root, ...rel.split("/"));
    if (!fs.existsSync(dir)) continue;
    const res = scanRoot(dir, config.rootItems ?? []);
    for (const m of res.modules) modules.add(m);
    // crates/monocode-gpui/src (the thin bin: main.rs only) belongs to rootCrate; a
    // zptah-<x> source root's own root module belongs to that crate (zptah-shell is rootCrate).
    const dirName = rel.split("/").slice(-2)[0] ?? "";
    const rootCrate = dirName.startsWith("zptah-") ? dirName : config.layers.rootCrate;
    const crateFor = (name) => (name === ROOT_MODULE || name.startsWith(ROOT_ITEM_PREFIX) ? rootCrate : config.modules[name]);
    // "shims": { "<source root>": [top-level modules] }. In that root those modules are shim files
    // that mount test files of the shell crate (their production code lives in another crate), so
    // an edge that starts in them belongs to rootCrate, whatever "modules" maps the module to.
    const shimmed = new Set(config.shims?.[rel] ?? []);
    const fromCrateOf = (name) => (shimmed.has(name) ? rootCrate : crateFor(name));
    for (const r of res.refs) refs.push({ ...r, root: rel, fromCrate: fromCrateOf(r.from), toCrate: crateFor(r.to) });
  }
  return { refs, modules };
}

/** Group back-edge references of one pass: Map "from>to" -> {from, to, count, sites}. */
export function backEdges(config, refs, pass) {
  const edges = new Map();
  for (const r of refs) {
    if (pass === "production" && r.test) continue;
    const { fromCrate, toCrate } = r;
    if (!fromCrate || !toCrate || !isBackEdge(config, fromCrate, toCrate)) continue;
    const key = `${r.from}>${r.to}`;
    const edge = edges.get(key) ?? { from: r.from, to: r.to, fromCrate, toCrate, count: 0, sites: [] };
    edge.count++;
    edge.sites.push(`${r.root}/${r.file}:${r.line}`);
    edges.set(key, edge);
  }
  return edges;
}

function pairLabel(edge) {
  return `${edge.from} (${edge.fromCrate}) -> ${edge.to} (${edge.toCrate})`;
}

/** Compare one pass with its baseline; returns error strings. */
export function compareBaseline(config, edges, pass) {
  const errors = [];
  const baseline = new Map((config.baseline?.[pass] ?? []).map((e) => [`${e.from}>${e.to}`, e]));
  for (const [key, edge] of [...edges].sort()) {
    const base = baseline.get(key);
    if (base && edge.count <= base.count) continue;
    const verb = base ? `grew from ${base.count} to ${edge.count}` : `${edge.count} ref(s), baseline 0`;
    const shown = edge.sites.slice(0, 8).join(", ") + (edge.sites.length > 8 ? ", ..." : "");
    errors.push(`[${pass}] new back-edge ${pairLabel(edge)}: ${verb}\n    at ${shown}\n    ${FIX_RULES}`);
  }
  for (const [key, base] of baseline) {
    const now = edges.get(key)?.count ?? 0;
    if (now < base.count) {
      const what = now === 0 ? "pair is gone" : `count is now ${now}`;
      errors.push(`[${pass}] stale entry ${base.from} -> ${base.to} (baseline ${base.count}, ${what}): ${now === 0 ? "remove" : "lower"} it in layers.json (node scripts/check-gpui-layers.mjs --update)`);
    }
  }
  return errors;
}

function parseMembers(manifestText) {
  const m = /\[workspace\][\s\S]*?\bmembers\s*=\s*\[([\s\S]*?)\]/.exec(manifestText);
  if (!m) return [];
  return [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]);
}

/** Every `zptah-*` workspace member needs [profile.native-dev.package.<name>] debug = "line-tables-only". */
export function checkProfileOverrides(root, config) {
  const errors = [];
  const manifestPath = path.join(root, ...config.workspaceManifest.split("/"));
  if (!fs.existsSync(manifestPath)) return [`workspace manifest not found: ${config.workspaceManifest}`];
  const text = fs.readFileSync(manifestPath, "utf8");
  const manifestDir = path.dirname(manifestPath);
  for (const member of parseMembers(text)) {
    let name = path.posix.basename(member);
    const memberToml = path.join(manifestDir, ...member.split("/"), "Cargo.toml");
    if (fs.existsSync(memberToml)) {
      const nm = /^\s*name\s*=\s*"([^"]+)"/m.exec(fs.readFileSync(memberToml, "utf8").split(/^\[(?!package\])/m)[0]);
      if (nm) name = nm[1];
    }
    if (!name.startsWith("zptah-")) continue;
    const header = new RegExp(`^\\[profile\\.native-dev\\.package\\.(?:"${name}"|${name})\\]\\s*$`, "m");
    const hm = header.exec(text);
    const body = hm ? text.slice(hm.index + hm[0].length).split(/^\[/m)[0] : "";
    if (!hm || !/^\s*debug\s*=\s*"line-tables-only"/m.test(body)) {
      errors.push(`workspace member ${name} lacks [profile.native-dev.package.${name}] debug = "line-tables-only" in ${config.workspaceManifest}`);
    }
  }
  return errors;
}

function validateConfig(config) {
  const errors = [];
  const crates = new Set([config.layers.rootCrate, ...Object.keys(config.layers.allowed)]);
  for (const [mod, crate] of Object.entries(config.modules)) {
    if (!crates.has(crate)) errors.push(`module ${mod} is mapped to unknown crate ${crate}`);
  }
  return errors;
}

// ---------------------------------------------------------------------------
// layers.json writing

export function formatConfig(config) {
  const text = JSON.stringify(config, null, 2);
  return (
    text.replace(
      /\{\s*"from": ("[^"]*"),\s*"to": ("[^"]*"),\s*"count": (\d+)\s*\}/g,
      '{ "from": $1, "to": $2, "count": $3 }',
    ) + "\n"
  );
}

function toBaseline(edges) {
  return [...edges.values()]
    .map(({ from, to, count }) => ({ from, to, count }))
    .sort((a, b) => a.from.localeCompare(b.from) || a.to.localeCompare(b.to));
}

function totals(entries) {
  return { pairs: entries.length, refs: entries.reduce((n, e) => n + e.count, 0) };
}

/** Run the checker. Returns { code, out: string[] }. */
export function run({ root, configFile, update = false, allowNew = false }) {
  const out = [];
  const configPath = path.join(root, ...configFile.split(/[\\/]/));
  const config = JSON.parse(fs.readFileSync(configPath, "utf8"));
  const errors = validateConfig(config);

  const { refs, modules } = scanAll(root, config);
  for (const mod of [...modules].sort()) {
    if (!config.modules[mod]) errors.push(`unmapped module ${mod}: add it to "modules" in ${toPosix(configFile)} (spec 'Target crate layout')`);
  }
  errors.push(...checkProfileOverrides(root, config));

  const passes = { production: backEdges(config, refs, "production"), all: backEdges(config, refs, "all") };

  if (update) {
    const refusals = [];
    for (const [pass, edges] of Object.entries(passes)) {
      if (!allowNew) {
        const old = new Map((config.baseline?.[pass] ?? []).map((e) => [`${e.from}>${e.to}`, e.count]));
        for (const [key, edge] of edges) {
          if (!old.has(key)) refusals.push(`[${pass}] would add new entry ${edge.from} -> ${edge.to} (${edge.count})`);
          else if (edge.count > old.get(key)) refusals.push(`[${pass}] would raise ${edge.from} -> ${edge.to} from ${old.get(key)} to ${edge.count}`);
        }
      }
    }
    const fatal = [...errors, ...refusals.map((r) => `${r}; refusing without --allow-new`)];
    if (fatal.length) return { code: 1, out: fatal };
    config.baseline = { production: toBaseline(passes.production), all: toBaseline(passes.all) };
    fs.writeFileSync(configPath, formatConfig(config));
    const p = totals(config.baseline.production);
    const a = totals(config.baseline.all);
    return { code: 0, out: [`updated ${toPosix(configFile)}: production ${p.pairs} pairs / ${p.refs} refs, all ${a.pairs} pairs / ${a.refs} refs`] };
  }

  for (const [pass, edges] of Object.entries(passes)) errors.push(...compareBaseline(config, edges, pass));
  if (errors.length) return { code: 1, out: [...errors, `gpui layers: ${errors.length} problem(s)`] };
  const p = totals(toBaseline(passes.production));
  const a = totals(toBaseline(passes.all));
  return { code: 0, out: [`gpui layers: ok (production ${p.pairs} pairs / ${p.refs} refs, all ${a.pairs} pairs / ${a.refs} refs)`] };
}

export function main(argv) {
  const args = { root: path.resolve(path.dirname(fileURLToPath(import.meta.url)), ".."), configFile: DEFAULT_CONFIG, update: false, allowNew: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--update") args.update = true;
    else if (a === "--allow-new") args.allowNew = true;
    else if (a === "--root") args.root = path.resolve(argv[++i]);
    else if (a === "--config") args.configFile = argv[++i];
    else {
      console.error(`unknown argument ${a}`);
      return 1;
    }
  }
  if (args.allowNew && !args.update) {
    console.error("--allow-new only makes sense with --update");
    return 1;
  }
  const { code, out } = run(args);
  for (const line of out) (code === 0 ? console.log : console.error)(line);
  return code;
}

const isMain = () => {
  if (!process.argv[1]) return false;
  try {
    return fs.realpathSync(fileURLToPath(import.meta.url)) === fs.realpathSync(path.resolve(process.argv[1]));
  } catch {
    return false;
  }
};
if (isMain()) {
  process.exitCode = main(process.argv.slice(2));
}
