import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { extractRefs, isCfgTestCond, rootItemsOf, run, sanitize, scanRoot, stripCfgTest } from "./check-gpui-layers.mjs";

const script = path.join(path.dirname(fileURLToPath(import.meta.url)), "check-gpui-layers.mjs");

const BASE_CONFIG = {
  sourceRoots: ["crates/monocode-gpui/src"],
  workspaceManifest: "crates/monocode-gpui/Cargo.toml",
  layers: {
    rootCrate: "zptah-shell",
    allowed: {
      "zptah-base": [],
      "zptah-widgets": ["zptah-base"],
      "zptah-shell": ["zptah-base", "zptah-widgets"],
    },
  },
  rootItems: [],
  modules: { theme: "zptah-base", panel: "zptah-widgets", shell: "zptah-shell" },
  baseline: { production: [], all: [] },
};

const tempRoots = [];
process.on("exit", () => {
  for (const dir of tempRoots) fs.rmSync(dir, { recursive: true, force: true });
});

const MANIFEST = '[workspace]\nmembers = [".", "../monocode-core"]\n';

/** Build a temp repo: files is { "rel/path.rs": text }, config overrides are merged shallowly. */
function fixture(files, { config = {}, manifest = MANIFEST } = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "gpui-layers-"));
  tempRoots.push(root);
  const write = (rel, text) => {
    const full = path.join(root, ...rel.split("/"));
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, text);
  };
  write("crates/monocode-gpui/Cargo.toml", manifest);
  write("crates/monocode-gpui/layers.json", JSON.stringify({ ...structuredClone(BASE_CONFIG), ...config }));
  for (const [rel, text] of Object.entries(files)) write(`crates/monocode-gpui/src/${rel}`, text);
  return root;
}

const check = (root, opts = {}) => run({ root, configFile: "crates/monocode-gpui/layers.json", ...opts });
const readConfig = (root) => JSON.parse(fs.readFileSync(path.join(root, "crates/monocode-gpui/layers.json"), "utf8"));
const names = (refs) => refs.map((r) => r.name);

test("crate::{...} with nested braces yields the first identifier of every entry", () => {
  const text = sanitize("use crate::{theme, panel::{a, b}, shell::x::y as z, self_helper};");
  assert.deepEqual(names(extractRefs(text, ["x"])), ["theme", "panel", "shell", "self_helper"]);
});

test("a plain crate::x::y path is one reference", () => {
  const text = sanitize("fn f() { crate::theme::paint(crate::panel::Panel::new()); }");
  assert.deepEqual(names(extractRefs(text, ["x"])), ["theme", "panel"]);
});

test("$crate and foo_crate:: are not references", () => {
  const text = sanitize("macro_rules! m { () => { $crate::theme::a() } } use other_crate::theme;");
  assert.deepEqual(extractRefs(text, ["x"]), []);
});

test("super:: in a top-level file points at the crate root, deeper or inline super does not", () => {
  const top = sanitize("use super::theme;\nuse super::{panel, shell::S};\nmod inner { use super::theme; }");
  assert.deepEqual(names(extractRefs(top, ["x"])), ["theme", "panel", "shell"]);
  const nested = sanitize("use super::theme;\nuse super::super::panel;");
  assert.deepEqual(names(extractRefs(nested, ["x", "y"])), ["panel"]);
});

test("comments, doc comments and string literals are ignored", () => {
  const source = [
      "// use crate::theme;",
      "/// see [`crate::panel`]",
      "/* crate::shell /* nested crate::theme */ crate::panel */",
      'let a = "crate::theme";',
      'let b = r#"crate::panel "quoted" crate::shell"#;',
      "let c = '\"'; let d: &'static str = \"\\\" crate::theme\";",
      "use crate::real;",
    ].join("\n");
  const text = sanitize(source);
  assert.deepEqual(names(extractRefs(text, ["x"])), ["real"]);
  assert.equal(text.length, source.length);
  assert.equal(text.split("\n").length, 7);
});

test("cfg(test) items and blocks are stripped, other items stay", () => {
  const src = [
    "use crate::theme;",
    "#[cfg(test)]",
    "mod tests { use crate::panel; fn f() { let _ = { 1 }; } }",
    "#[cfg(test)]",
    "use crate::shell::Thing;",
    "#[cfg(all(test, target_os = \"macos\"))]",
    "#[allow(dead_code)]",
    "fn only_test() { crate::shell::go(); }",
    "fn real() { crate::panel::go(); }",
  ].join("\n");
  const stripped = stripCfgTest(sanitize(src));
  assert.deepEqual(names(extractRefs(stripped, ["x"])), ["theme", "panel"]);
  assert.equal(stripped.split("\n").length, src.split("\n").length);
});

test("root items are collected at depth 0 only, actions! included", () => {
  const items = rootItemsOf(
    sanitize("actions!(app, [Quit, Other]);\nfn quit() { fn inner() {} }\npub(crate) static ALLOC: u8 = 0;\nstruct S { a: u8 }"),
  );
  assert.deepEqual([...items].sort(), ["ALLOC", "Other", "Quit", "S", "quit"]);
});

test("scanRoot finds crate::<root item> references from a low module", () => {
  const root = fixture({
    "lib.rs": "mod theme;\nmod shell;\npub fn quit() {}\n",
    "theme.rs": "pub fn f() { crate::quit(); }\n",
    "shell.rs": "pub fn g() { crate::theme::f(); }\n",
  });
  const { refs } = scanRoot(path.join(root, "crates", "monocode-gpui", "src"));
  assert.deepEqual(
    refs.map((r) => `${r.from}>${r.to}:${r.file}:${r.line}`).sort(),
    ["shell>theme:shell.rs:1", "theme>root::quit:theme.rs:1"],
  );
});

test("lib.rs is the crate root, main.rs is ignored beside it; main.rs is the root alone", () => {
  const both = fixture({ "lib.rs": "pub fn quit() {}\n", "main.rs": "fn main() { monocode::run() }\n", "theme.rs": "use crate::quit;\n" });
  const a = scanRoot(path.join(both, "crates", "monocode-gpui", "src"));
  assert.equal(a.rootRel, "lib.rs");
  assert.deepEqual([...a.modules], ["theme"]);
  const only = fixture({ "main.rs": "fn quit() {}\nfn main() {}\n", "theme.rs": "use crate::quit;\n" });
  assert.equal(scanRoot(path.join(only, "crates", "monocode-gpui", "src")).rootRel, "main.rs");
});

test("production pass drops cfg(test) code, *test* files, tests/ dirs and cfg(test) mod files", () => {
  const root = fixture({
    "lib.rs": "mod theme;\n",
    "theme.rs": "#[cfg(test)]\nmod helpers;\nuse crate::shell::A;\n#[cfg(test)]\nmod t { use crate::shell::B; }\n",
    "theme/helpers.rs": "use crate::shell::C;\n",
    "theme/foo_tests.rs": "use crate::shell::D;\n",
    "theme/tests/x.rs": "use crate::shell::E;\n",
    "shell.rs": "",
  });
  const prod = check(root);
  assert.equal(prod.code, 1);
  const lines = prod.out.join("\n");
  assert.match(lines, /\[production\] new back-edge theme \(zptah-base\) -> shell \(zptah-shell\): 1 ref/);
  assert.match(lines, /\[all\] new back-edge theme \(zptah-base\) -> shell \(zptah-shell\): 5 ref/);
  assert.match(lines, /theme\.rs:3/);
});

test("an allowed edge passes, a new back-edge fails and names pair, file, line and the fix rule", () => {
  const ok = fixture({ "lib.rs": "", "shell.rs": "use crate::theme::T;\n", "theme.rs": "" });
  const res = check(ok);
  assert.equal(res.code, 0, res.out.join("\n"));

  const bad = fixture({ "lib.rs": "", "theme.rs": "use crate::{shell::S, panel};\n", "panel.rs": "", "shell.rs": "" });
  const out = check(bad).out.join("\n");
  assert.equal(check(bad).code, 1);
  assert.match(out, /theme \(zptah-base\) -> shell \(zptah-shell\)/);
  assert.match(out, /theme \(zptah-base\) -> panel \(zptah-widgets\)/);
  assert.match(out, /src\/theme\.rs:1/);
  assert.match(out, /move the data down/);
  assert.match(out, /action/);
  assert.match(out, /trait or Global/);
});

test("a baselined back-edge passes, a higher count fails", () => {
  const files = { "lib.rs": "", "theme.rs": "use crate::shell::A;\nuse crate::shell::B;\n", "shell.rs": "" };
  const base = { production: [{ from: "theme", to: "shell", count: 2 }], all: [{ from: "theme", to: "shell", count: 2 }] };
  assert.equal(check(fixture(files, { config: { baseline: base } })).code, 0);
  const low = { production: [{ from: "theme", to: "shell", count: 1 }], all: [{ from: "theme", to: "shell", count: 1 }] };
  const res = check(fixture(files, { config: { baseline: low } }));
  assert.equal(res.code, 1);
  assert.match(res.out.join("\n"), /grew from 1 to 2/);
});

test("a stale baseline entry (pair gone or lower count) fails", () => {
  const files = { "lib.rs": "", "theme.rs": "use crate::shell::A;\n", "shell.rs": "" };
  const gone = { production: [{ from: "theme", to: "panel", count: 1 }], all: [] };
  const goneRes = check(fixture({ ...files, "panel.rs": "" }, { config: { baseline: { production: [...gone.production, { from: "theme", to: "shell", count: 1 }], all: [{ from: "theme", to: "shell", count: 1 }] } } }));
  assert.equal(goneRes.code, 1);
  assert.match(goneRes.out.join("\n"), /stale entry theme -> panel .*pair is gone.*remove it/);
  const high = { production: [{ from: "theme", to: "shell", count: 3 }], all: [{ from: "theme", to: "shell", count: 1 }] };
  const lowRes = check(fixture(files, { config: { baseline: high } }));
  assert.equal(lowRes.code, 1);
  assert.match(lowRes.out.join("\n"), /stale entry theme -> shell .*count is now 1.*lower it/);
});

test("an unmapped module fails", () => {
  const res = check(fixture({ "lib.rs": "", "mystery.rs": "", "theme.rs": "" }));
  assert.equal(res.code, 1);
  assert.match(res.out.join("\n"), /unmapped module mystery/);
});

test("--update refuses to add new entries without --allow-new and leaves the file alone", () => {
  const root = fixture({ "lib.rs": "", "theme.rs": "use crate::shell::A;\n", "shell.rs": "" });
  const before = fs.readFileSync(path.join(root, "crates/monocode-gpui/layers.json"), "utf8");
  const res = check(root, { update: true });
  assert.equal(res.code, 1);
  assert.match(res.out.join("\n"), /would add new entry theme -> shell.*--allow-new/);
  assert.equal(fs.readFileSync(path.join(root, "crates/monocode-gpui/layers.json"), "utf8"), before);

  const forced = check(root, { update: true, allowNew: true });
  assert.equal(forced.code, 0, forced.out.join("\n"));
  assert.deepEqual(readConfig(root).baseline.production, [{ from: "theme", to: "shell", count: 1 }]);
  assert.equal(check(root).code, 0);
});

test("--update shrinks the baseline without --allow-new", () => {
  const root = fixture(
    { "lib.rs": "", "theme.rs": "use crate::shell::A;\n", "shell.rs": "" },
    { config: { baseline: { production: [{ from: "theme", to: "shell", count: 4 }], all: [{ from: "theme", to: "shell", count: 4 }] } } },
  );
  assert.equal(check(root).code, 1);
  assert.equal(check(root, { update: true }).code, 0);
  assert.deepEqual(readConfig(root).baseline.all, [{ from: "theme", to: "shell", count: 1 }]);
});

test("every zptah-* workspace member needs the native-dev debug override", () => {
  const files = { "lib.rs": "" };
  const missing = fixture(files, { manifest: '[workspace]\nmembers = [".", "../zptah-base"]\n' });
  const res = check(missing);
  assert.equal(res.code, 1);
  assert.match(res.out.join("\n"), /zptah-base lacks \[profile\.native-dev\.package\.zptah-base\]/);

  const wrongValue = fixture(files, {
    manifest: '[workspace]\nmembers = [".", "../zptah-base"]\n[profile.native-dev.package.zptah-base]\ndebug = 0\n',
  });
  assert.equal(check(wrongValue).code, 1);

  const good = fixture(files, {
    manifest:
      '[workspace]\nmembers = [".", "../zptah-base", "../monocode-core"]\n[profile.native-dev.package.zptah-base]\nopt-level = 0\ndebug = "line-tables-only"\n',
  });
  assert.equal(check(good).code, 0, check(good).out.join("\n"));
});

test("CLI exits 0 on a clean tree and 1 on a violation", () => {
  const ok = fixture({ "lib.rs": "", "theme.rs": "" });
  const okRun = spawnSync(process.execPath, [script, "--root", ok], { encoding: "utf8" });
  assert.equal(okRun.status, 0, okRun.stderr);
  const bad = fixture({ "lib.rs": "", "theme.rs": "use crate::shell::A;\n", "shell.rs": "" });
  const badRun = spawnSync(process.execPath, [script, "--root", bad], { encoding: "utf8" });
  assert.equal(badRun.status, 1);
  assert.match(badRun.stderr, /new back-edge/);
});

test("cfg(test) on a struct field, enum variant or match arm does not swallow the next item", () => {
  const field = stripCfgTest(
    sanitize("struct S { #[cfg(test)] a: Vec<u8, A>, b: crate::settings::B }\nimpl S { fn f() { crate::shell::x(); } }"),
  );
  assert.deepEqual(names(extractRefs(field, ["x"])), ["settings", "shell"]);
  const lastField = stripCfgTest(sanitize("struct S { b: crate::settings::B, #[cfg(test)] a: u8 }\nfn f() { crate::shell::x(); }"));
  assert.deepEqual(names(extractRefs(lastField, ["x"])), ["settings", "shell"]);
  const variant = stripCfgTest(
    sanitize("enum E { A(crate::settings::B), #[cfg(test)] T(crate::theme::C), #[cfg(test)] U }\nfn f() { crate::shell::x(); }"),
  );
  assert.deepEqual(names(extractRefs(variant, ["x"])), ["settings", "shell"]);
  const arm = stripCfgTest(
    sanitize("fn f(v: u8) { match v { #[cfg(test)] 1 => crate::theme::a(), _ => crate::panel::b() } crate::shell::x(); }"),
  );
  assert.deepEqual(names(extractRefs(arm, ["x"])), ["panel", "shell"]);
  const generic = stripCfgTest(sanitize("#[cfg(test)]\nstruct G<A, B> { a: crate::theme::T }\nfn f() { crate::shell::x(); }"));
  assert.deepEqual(names(extractRefs(generic, ["x"])), ["shell"]);
});

test("cfg conditions: all(.., test) is test-only, any(test, ..) stays production", () => {
  assert.equal(isCfgTestCond("test"), true);
  assert.equal(isCfgTestCond('all(test, target_os = "macos")'), true);
  assert.equal(isCfgTestCond('all(feature = "x", test)'), true);
  assert.equal(isCfgTestCond('any(test, feature = "test-support")'), false);
  assert.equal(isCfgTestCond("not(test)"), false);
  const stripped = stripCfgTest(sanitize('#[cfg(all(feature = "x", test))]\nfn a() { crate::theme::t(); }\n#[cfg(any(test, feature = "s"))]\nfn b() { crate::panel::p(); }'));
  assert.deepEqual(names(extractRefs(stripped, ["x"])), ["panel"]);
});

test("#[path] modules use the declared module path for super:: hops", () => {
  const root = fixture({
    "lib.rs": "mod markdown;\nmod theme;\n",
    "markdown.rs": "#[path = \"markdown/mermaid.rs\"]\nmod mermaid;\n",
    "markdown/mermaid.rs": "#[path = \"mermaid_curves.rs\"]\nmod curves;\n",
    "markdown/mermaid_curves.rs": "use super::super::super::theme::T;\nuse super::super::Other;\n",
    "theme.rs": "",
  });
  const { refs } = scanRoot(path.join(root, "crates", "monocode-gpui", "src"));
  assert.deepEqual(refs.map((r) => `${r.from}>${r.to}`), ["markdown>theme"]);
});

test("a #[path] file counts for the module that declares it, not for the directory it sits in", () => {
  const root = fixture({
    "lib.rs": "mod shell;\nmod theme;\n",
    "theme.rs": "#[cfg(test)]\n#[path = \"shell/theme_tests.rs\"]\nmod tests;\n",
    "shell/theme_tests.rs": "use crate::shell::Shell;\n",
    "shell.rs": "pub struct Shell;\n",
  });
  const { refs } = scanRoot(path.join(root, "crates", "monocode-gpui", "src"));
  assert.deepEqual(refs.map((r) => `${r.from}>${r.to}`), ["theme>shell"]);
});

test("a zptah-* source root's own root module belongs to that crate, not to the shell", () => {
  const root = fixture(
    { "lib.rs": "" },
    {
      config: {
        sourceRoots: ["crates/monocode-gpui/src", "crates/zptah-base/src"],
        layers: {
          rootCrate: "zptah-shell",
          allowed: { "zptah-base": [], "zptah-widgets": ["zptah-base"], "zptah-shell": ["zptah-base", "zptah-widgets"] },
        },
      },
    },
  );
  const lib = path.join(root, "crates", "zptah-base", "src");
  fs.mkdirSync(lib, { recursive: true });
  fs.writeFileSync(path.join(lib, "lib.rs"), "pub mod panel;\nuse crate::panel::P;\n");
  fs.writeFileSync(path.join(lib, "panel.rs"), "");
  fs.writeFileSync(path.join(root, "crates/monocode-gpui/Cargo.toml"), MANIFEST);
  const res = check(root);
  assert.equal(res.code, 1);
  assert.match(res.out.join("\n"), /<root> \(zptah-base\) -> panel \(zptah-widgets\)/);
});

test("the CLI also runs through a symlink", (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "gpui-layers-link-"));
  tempRoots.push(dir);
  const link = path.join(dir, "link.mjs");
  try {
    fs.symlinkSync(script, link);
  } catch {
    t.skip("symlinks not permitted here");
    return;
  }
  const bad = fixture({ "lib.rs": "", "theme.rs": "use crate::shell::A;\n", "shell.rs": "" });
  const res = spawnSync(process.execPath, [link, "--root", bad], { encoding: "utf8" });
  assert.equal(res.status, 1);
});

test("shims: a listed top-level module of a source root counts as the root crate, others do not", () => {
  const files = { "lib.rs": "", "monos.rs": "use crate::shell::S;\n", "theme.rs": "use crate::shell::S;\n", "shell.rs": "" };
  const modules = { theme: "zptah-base", panel: "zptah-widgets", shell: "zptah-shell", monos: "zptah-widgets" };

  const without = check(fixture(files, { config: { modules } }));
  assert.equal(without.code, 1);
  assert.match(without.out.join("\n"), /monos \(zptah-widgets\) -> shell \(zptah-shell\)/);

  const shims = { "crates/monocode-gpui/src": ["monos"] };
  const withShim = check(fixture(files, { config: { modules, shims } }));
  const out = withShim.out.join("\n");
  assert.equal(withShim.code, 1);
  assert.doesNotMatch(out, /monos \(/);
  assert.match(out, /theme \(zptah-base\) -> shell \(zptah-shell\)/);

  const onlyMonos = { "lib.rs": "", "monos.rs": "use crate::shell::S;\n", "shell.rs": "" };
  const clean = check(fixture(onlyMonos, { config: { modules, shims } }));
  assert.equal(clean.code, 0, clean.out.join("\n"));
  assert.equal(check(fixture(onlyMonos, { config: { modules, shims: {} } })).code, 1);
});
