// Fork-local (Monoptah). Tests the pure parts of the local macOS release script:
// nothing here runs cargo, pushes to git or calls gh.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  BINARY,
  HOST_RELEASE_FILE,
  pinnedHostPackage,
  pinnedHostVersion,
  FEED_URL,
  InterruptedError,
  NOTES_FILE,
  LOCAL_CHECK_NOTE,
  LOCAL_CHECK_WARNING,
  MACOS_JOB_NAME,
  MACOS_WORKFLOW_FILE,
  WORKFLOW_FILE,
  buildCommand,
  buildEnv,
  cancelCommand,
  dispatchArgs,
  manualDispatch,
  pickRun,
  CI_POLL_MS,
  CI_RUNS_JQ,
  ciRunsPath,
  ciVerdict,
  evaluatePreconditions,
  failureOf,
  isStuck,
  evaluateEarlyJobs,
  awaitLimitWarning,
  interruptActions,
  formatCommand,
  gatherState,
  originMatchesRepository,
  interruptedMessage,
  macosReleaseFiles,
  packageCommand,
  parseArgs,
  publishCommands,
  readUpdaterPubkey,
  recoveryMessage,
  runRelease,
  sdkProblem,
  USAGE,
  tagFor,
  describeMacosPlan,
  macosDispatchArgs,
  macosRunListArgs,
  macosVerdict,
  manualMacosDispatch,
  planMacosRun,
  readMacosRuns,
  waitForCi,
} from "./native-release-macos-local.mjs";
import { assetNames } from "./package-native-monoptah.mjs";

const root = fileURLToPath(new URL("../", import.meta.url));
// Workflow and doc text is read with LF line ends, so a CRLF checkout (Windows) gives the same text.
const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8").replace(/\r\n/g, "\n");
// The release dir path as the script builds it (join uses backslashes on Windows).
const NOTES_OUT = join("/tmp/out", "release-notes.md");
const V = "0.40.5";
const SHA = "a".repeat(40);

test("arguments: a plain version, optional --dry-run, nothing else", () => {
  const base = { version: V, dryRun: false, recheck: false, since: undefined, notesFile: undefined, ciTimeoutMinutes: 60, macosTimeoutMinutes: 120, localCheck: false };
  assert.deepEqual(parseArgs([V]), base);
  assert.deepEqual(parseArgs([V, "--dry-run"]), { ...base, dryRun: true });
  assert.deepEqual(parseArgs(["--dry-run", V, "--recheck"]), { ...base, dryRun: true, recheck: true });
  assert.deepEqual(parseArgs([V, "--since", "native-v0.40.0", "--notes=hl.md"]), {
    ...base,
    since: "native-v0.40.0",
    notesFile: "hl.md",
  });
  assert.equal(parseArgs([V, "--ci-timeout", "90"]).ciTimeoutMinutes, 90);
  assert.equal(parseArgs([V, "--ci-timeout=0.5"]).ciTimeoutMinutes, 0.5);
  assert.equal(parseArgs([V, "--macos-timeout", "45"]).macosTimeoutMinutes, 45);
  assert.equal(parseArgs([V, "--macos-timeout=0.5"]).macosTimeoutMinutes, 0.5);
  assert.equal(parseArgs([V, "--macos-timeout", "45"]).ciTimeoutMinutes, 60);
  assert.throws(() => parseArgs([V, "--macos-timeout", "0"]), /--macos-timeout needs a number of minutes above 0/);
  assert.throws(() => parseArgs([V, "--macos-timeout", "abc"]), /--macos-timeout needs a number of minutes above 0/);
  assert.throws(() => parseArgs([V, "--macos-timeout"]), /--macos-timeout needs a value/);
  assert.throws(() => parseArgs([V, "--ci-timeout", "0"]), /number of minutes above 0/);
  assert.throws(() => parseArgs([V, "--ci-timeout", "abc"]), /number of minutes above 0/);
  assert.throws(() => parseArgs([V, "--since"]), /--since needs a value/);
  assert.throws(() => parseArgs([V, "--notes", "--dry-run"]), /--notes needs a value/);
  assert.throws(() => parseArgs([]), /usage/);
  assert.throws(() => parseArgs(["--dry-run"]), /usage/);
  assert.throws(() => parseArgs(["0.40.5-preview.1"]), /plain native release version/);
  assert.throws(() => parseArgs(["v0.40.5"]), /plain native release version/);
  assert.throws(() => parseArgs([V, "0.40.6"]), /extra argument/);
  assert.throws(() => parseArgs([V, "--force"]), /Unknown option/);
  assert.equal(tagFor(V), "native-v0.40.5");
});

test("the compiled-in feed URL, public key and signing secrets match the release workflow", () => {
  const workflow = read(".github/workflows/native-release-monoptah.yml");
  const value = (name) => new RegExp(`^  ${name}: (\\S+)$`, "m").exec(workflow)?.[1];
  assert.ok(value("NATIVE_FEED_URL"));
  assert.equal(FEED_URL, value("NATIVE_FEED_URL"));
  const pubkey = readUpdaterPubkey(read("assets/native/updater.pub"));
  // The workflow reads the key from the file; it holds no second copy.
  assert.equal(value("NATIVE_UPDATER_PUBKEY"), undefined);
  assert.ok(!workflow.includes(pubkey));
  assert.ok(workflow.includes("< assets/native/updater.pub"));
  assert.equal(FEED_URL, "https://github.com/hhoangg/zptah/releases/download/native-latest/latest.json");
  // Minisign key id 437A3F6DE4A767DD.
  assert.match(Buffer.from(pubkey, "base64").toString("utf8"), /minisign public key: 437A3F6DE4A767DD\n/);
  assert.throws(() => readUpdaterPubkey("\n"), /does not hold one updater public key/);
  assert.throws(() => readUpdaterPubkey("two words"), /does not hold one updater public key/);
  assert.equal(readUpdaterPubkey(" KEY\n"), "KEY");
});

test("the build environment carries the release settings and never the signing key", () => {
  const env = buildEnv(V, "PUBKEY", {
    PATH: "/bin",
    CARGO_TARGET_DIR: "/elsewhere",
    CARGO_BUILD_TARGET_DIR: "/elsewhere",
    TAURI_SIGNING_PRIVATE_KEY: "secret",
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "secret",
    UPDATER_SIGNING_KEY: "secret",
    UPDATER_SIGNING_KEY_PASSWORD: "secret",
  });
  assert.equal(env.MONOCODE_NATIVE_VERSION, V);
  assert.equal(env.MONOCODE_NATIVE_UPDATER_ENDPOINT, FEED_URL);
  assert.equal(env.MONOCODE_NATIVE_UPDATER_PUBKEY, "PUBKEY");
  assert.equal(env.PATH, "/bin");
  assert.deepEqual(Object.keys(env).filter((k) => /^(TAURI_SIGNING|UPDATER_SIGNING)/.test(k)), []);
  // The binary path is fixed, so cargo must not build into another directory.
  assert.equal(env.CARGO_TARGET_DIR, undefined);
  assert.equal(env.CARGO_BUILD_TARGET_DIR, undefined);
});

test("build and package commands match the workflow's macOS build", () => {
  const { command, args } = buildCommand();
  assert.equal(command, "cargo");
  assert.equal(
    args.join(" "),
    "build --locked --manifest-path crates/monocode-gpui/Cargo.toml -p monocode-gpui --target-dir crates/monocode-gpui/target --target aarch64-apple-darwin --release",
  );
  assert.deepEqual(packageCommand(V, "/tmp/out").args, ["scripts/package-native-monoptah.mjs", BINARY, "/tmp/out", V]);
  assert.equal(BINARY, "crates/monocode-gpui/target/aarch64-apple-darwin/release/monocode-gpui");
});

test("exactly the three macOS files are selected, ignoring the metadata json", () => {
  const names = assetNames(V);
  const listing = ["artifacts-macos-aarch64.json", names.sha256, names.zip, names.updater];
  assert.deepEqual(macosReleaseFiles(V, listing), [names.updater, names.zip, names.sha256]);
  assert.throws(() => macosReleaseFiles(V, listing.slice(0, 3)), /exactly one file matching/);
  assert.throws(() => macosReleaseFiles(V, []), /found 0/);
  // Files of another version do not count.
  assert.throws(() => macosReleaseFiles("0.40.6", listing), /found 0/);
});

test("the macOS SDK must be 26 or newer", () => {
  assert.equal(sdkProblem("26.2\n"), null);
  assert.equal(sdkProblem("27.0"), null);
  assert.match(sdkProblem("15.5"), /pre-macOS 26/);
  assert.match(sdkProblem(""), /unknown/);
});

const good = {
  originUrl: "git@github.com:hhoangg/zptah.git",
  fetchOk: true,
  branch: "main",
  head: SHA,
  originMain: SHA,
  dirty: "",
  localTag: false,
  remoteTag: false,
  remoteTagCheckFailed: null,
  ghAuthed: true,
  release: "absent",
  hostPackage: "zptah-host",
  hostVersion: "1.4.0+zptah",
};

test("preconditions pass for a clean, current main and do not look at CI", () => {
  assert.deepEqual(evaluatePreconditions(good, V), []);
});

test("every precondition failure is reported with an actionable message", () => {
  const cases = [
    [{ fetchOk: false, fetchError: "no network" }, /git fetch origin failed: no network/],
    [{ branch: "feat/x" }, /not main.*git switch main/],
    [{ branch: "" }, /\(detached\)/],
    [{ head: "b".repeat(40) }, /not origin\/main.*git pull --ff-only/],
    [{ dirty: " M package.json" }, /tracked changes.*package\.json/s],
    [{ localTag: true }, /already exists locally.*git tag -d native-v0\.40\.5/],
    [{ remoteTag: true }, /already exists on origin/],
    [{ remoteTagCheckFailed: "denied" }, /Could not check the tag on origin: denied/],
    [{ ghAuthed: false }, /gh auth login/],
    [{ originUrl: "git@github.com:hhoangg/monoptah.git" }, /remote "origin" is "git@github.com:hhoangg\/monoptah.git", not hhoangg\/zptah/],
    [{ originUrl: "" }, /"origin" is missing, not hhoangg\/zptah/],
    [{ tauriCli: false }, /node_modules\/@tauri-apps\/cli is missing.*npm ci/],
    [{ hostPackage: "monocode-host" }, /pins the Host package "monocode-host", not "zptah-host"/],
    [{ hostPackage: null }, /\(unreadable\)/],
    [{ hostVersion: "1.2.1+monoptah" }, /pins the Host version "1\.2\.1\+monoptah", which does not end with "\+zptah"/],
    [{ hostVersion: null }, /Host version "\(unreadable\)"/],
    [{ release: "exists" }, /release native-v0\.40\.5 already exists/],
    [{ release: "error", releaseError: "HTTP 500" }, /only HTTP 404 means absent\): HTTP 500/],
  ];
  for (const [change, pattern] of cases) {
    const problems = evaluatePreconditions({ ...good, ...change }, V);
    assert.ok(problems.some((p) => pattern.test(p)), `${JSON.stringify(change)} -> ${problems.join(" | ")}`);
  }
  // Several problems are all listed.
  assert.equal(evaluatePreconditions({ ...good, branch: "x", ghAuthed: false }, V).length, 2);
});

test("a pin of the old monocode-host package blocks the release", () => {
  assert.equal(pinnedHostPackage('pub const HOST_PACKAGE_NAME: &str = "monocode-host";'), "monocode-host");
  assert.equal(pinnedHostPackage("nothing"), null);
  const state = gatherState(fakeRun(), { version: V, hostRelease: 'pub const HOST_PACKAGE_NAME: &str = "monocode-host";' });
  assert.ok(evaluatePreconditions(state, V).some((p) => /not "zptah-host"/.test(p)));
  // The checked-in pin is read from the right file and is one of the two known packages.
  assert.ok(["monocode-host", "zptah-host"].includes(pinnedHostPackage(readFileSync(HOST_RELEASE_FILE, "utf8"))));
});

test("a pinned Host version without the +zptah flavor blocks the release", () => {
  assert.equal(pinnedHostVersion('pub const HOST_VERSION: &str = "1.4.0+zptah";'), "1.4.0+zptah");
  assert.equal(pinnedHostVersion("nothing"), null);
  const pin = 'pub const HOST_PACKAGE_NAME: &str = "zptah-host";\npub const HOST_VERSION: &str = "1.2.1+monoptah";\n';
  const state = gatherState(fakeRun(), { version: V, hostRelease: pin });
  assert.ok(evaluatePreconditions(state, V).some((p) => /does not end with "\+zptah"/.test(p)));
  assert.ok(pinnedHostVersion(readFileSync(HOST_RELEASE_FILE, "utf8")).endsWith("+zptah"));
});

test("origin must point at the release repository in any git URL form", () => {
  for (const url of [
    "https://github.com/hhoangg/zptah.git",
    "https://github.com/hhoangg/zptah",
    "https://user@github.com/hhoangg/zptah.git/",
    "git@github.com:hhoangg/zptah.git",
    "ssh://git@github.com/hhoangg/zptah.git",
    "ssh://git@github.com:22/hhoangg/zptah.git",
    "HTTPS://github.com/HHoangg/Zptah.git",
  ]) assert.equal(originMatchesRepository(url), true, url);
  for (const url of [
    "",
    "https://github.com/hhoangg/monoptah.git",
    "git@github.com:hardbeat920/monocode.git",
    "https://github.com/hhoangg/zptah-fork.git",
    "https://github.com/evil/hhoangg/zptah.git",
    "https://example.com/hhoangg/zptah.git",
  ]) assert.equal(originMatchesRepository(url), false, url);
});

function fakeRun(overrides = {}) {
  const table = {
    "git remote get-url origin": { status: 0, stdout: "https://github.com/hhoangg/zptah.git\n" },
    "git fetch origin": { status: 0 },
    "git branch --show-current": { status: 0, stdout: "main\n" },
    "git rev-parse HEAD": { status: 0, stdout: `${SHA}\n` },
    "git rev-parse refs/remotes/origin/main": { status: 0, stdout: `${SHA}\n` },
    "git status --porcelain --untracked-files=no": { status: 0, stdout: "" },
    [`git rev-parse -q --verify refs/tags/native-v${V}`]: { status: 1 },
    [`git ls-remote --tags origin refs/tags/native-v${V}`]: { status: 0, stdout: "" },
    "gh auth status": { status: 0 },
    [`gh api repos/hhoangg/zptah/releases/tags/native-v${V}`]: { status: 1, stderr: "gh: Not Found (HTTP 404)" },
    "git tag --list native-v*": { status: 0, stdout: "native-v0.40.4\nnative-v0.40.5-preview.1\n" },
    "git merge-base --is-ancestor native-v0.40.4 HEAD": { status: 0 },
    "git log --first-parent -z --format=%H%n%s%n%b native-v0.40.4..HEAD": {
      status: 0,
      stdout:
        "c1\nfeat(ui): new panel (#7)\n\0c2\nMerge pull request #8 from hhoangg/fix/y\nfix: y\n\0",
    },
    "gh api repos/hhoangg/zptah/pulls/7 --jq {title: .title, labels: [.labels[].name]}": {
      status: 0,
      stdout: JSON.stringify({ title: "feat(ui): new panel", labels: [] }),
    },
    "gh api repos/hhoangg/zptah/pulls/8 --jq {title: .title, labels: [.labels[].name]}": {
      status: 0,
      stdout: JSON.stringify({ title: "fix(core): y is fixed", labels: [] }),
    },
    ...overrides,
  };
  return (command, args) => {
    const key = [command, ...args].join(" ");
    if (!(key in table)) throw new Error(`unexpected command: ${key}`);
    return { stdout: "", stderr: "", ...table[key] };
  };
}
const GOOD_PIN = 'pub const HOST_PACKAGE_NAME: &str = "zptah-host";\npub const HOST_VERSION: &str = "1.4.0+zptah";\n';
const docsNotes = `# zptah ${V}\n\nBody\n`;

test("gatherState reads the repository state through the injected runner", () => {
  const state = gatherState(fakeRun(), { version: V, hostRelease: GOOD_PIN });
  assert.deepEqual(evaluatePreconditions(state, V), []);
  assert.equal(state.release, "absent");
});

test("gatherState: only HTTP 404 means no release, other gh errors fail", () => {
  const key = `gh api repos/hhoangg/zptah/releases/tags/native-v${V}`;
  const exists = gatherState(fakeRun({ [key]: { status: 0, stdout: "{}" } }), { version: V });
  assert.equal(exists.release, "exists");
  const broken = gatherState(fakeRun({ [key]: { status: 1, stderr: "gh: Bad credentials (HTTP 401)" } }), { version: V });
  assert.equal(broken.release, "error");
  assert.ok(evaluatePreconditions(broken, V).some((p) => /HTTP 401/.test(p)));
});

test("gatherState: tags are detected", () => {
  const state = gatherState(
    fakeRun({
      [`git rev-parse -q --verify refs/tags/native-v${V}`]: { status: 0, stdout: SHA },
      [`git ls-remote --tags origin refs/tags/native-v${V}`]: { status: 0, stdout: `${SHA}\trefs/tags/native-v${V}\n` },
    }),
    { version: V, hostRelease: GOOD_PIN },
  );
  assert.equal(state.localTag, true);
  assert.equal(state.remoteTag, true);
  assert.equal(evaluatePreconditions(state, V).length, 2);
});

test("the CI query lists the native.yml push runs on main for the commit, in any state", () => {
  assert.equal(
    ciRunsPath(SHA),
    `repos/hhoangg/zptah/actions/workflows/native.yml/runs?head_sha=${SHA}&event=push&branch=main&per_page=100`,
  );
});

const run = (status, conclusion = null, id = 1) => ({ id, status, conclusion, url: `https://example.test/runs/${id}` });

test("ciVerdict: success wins, pending while unfinished or absent, failed when all finished without success", () => {
  assert.equal(ciVerdict([run("completed", "success")]), "success");
  assert.equal(ciVerdict([run("completed", "failure", 1), run("completed", "success", 2)]), "success");
  assert.equal(ciVerdict([run("in_progress"), run("completed", "failure", 2)]), "pending");
  assert.equal(ciVerdict([run("queued")]), "pending");
  assert.equal(ciVerdict([]), "pending");
  assert.equal(ciVerdict([run("completed", "failure")]), "failed");
  assert.equal(ciVerdict([run("completed", "cancelled", 1), run("completed", "skipped", 2)]), "failed");
});

const names = assetNames(V);
const params = {
  version: V,
  sha: SHA,
  dir: "/tmp/out",
  files: [names.updater, names.zip, names.sha256],
  notesFile: "/tmp/out/release-notes.md",
};

test("publish commands: tag at the checked commit, push only that tag, release with the three files", () => {
  const commands = publishCommands(params);
  assert.deepEqual(commands.map((c) => c.step), ["tag", "push-tag", "release"]);
  assert.deepEqual(commands[0].args, ["tag", "native-v0.40.5", SHA]);
  assert.deepEqual(commands[1].args, ["push", "origin", "refs/tags/native-v0.40.5"]);
  const release = commands[2].args;
  assert.deepEqual(release.slice(0, 2), ["release", "create"]);
  assert.equal(release[2], "native-v0.40.5");
  assert.deepEqual(release.slice(3, 6), params.files.map((n) => join("/tmp/out", n)));
  for (const flag of ["--verify-tag", "--latest=false"]) assert.ok(release.includes(flag));
  assert.equal(release[release.indexOf("--title") + 1], "zptah 0.40.5");
  assert.equal(release[release.indexOf("--notes-file") + 1], "/tmp/out/release-notes.md");
  assert.ok(!JSON.stringify(commands).includes("SIGNING"));
});

test("the workflow is dispatched by a file name that exists and accepts the tag, sha and request_id inputs", () => {
  const workflow = read(`.github/workflows/${WORKFLOW_FILE}`);
  assert.ok(workflow.includes("workflow_dispatch"));
  for (const input of ["tag", "sha", "request_id"]) assert.match(workflow, new RegExp(`inputs:[\\s\\S]*\\n      ${input}:`));
  // The run is found again by the request id in its name.
  assert.match(workflow, /^run-name: .*inputs\.tag.*inputs\.request_id/m);
  const args = dispatchArgs({ version: V, sha: SHA, requestId: "abc123" });
  assert.deepEqual(args.slice(0, 3), ["workflow", "run", "native-release-monoptah.yml"]);
  assert.deepEqual(args.slice(-6), ["-f", "tag=native-v0.40.5", "-f", `sha=${SHA}`, "-f", "request_id=abc123"]);
  assert.equal(manualDispatch(V), "gh workflow run native-release-monoptah.yml --repo hhoangg/zptah --ref main -f tag=native-v0.40.5");
  assert.equal(cancelCommand(4242), "gh run cancel 4242 --repo hhoangg/zptah");
  const runs = [
    { databaseId: 1, displayTitle: "Native release native-v0.40.5 other", url: "u1" },
    { databaseId: 2, displayTitle: "Native release native-v0.40.5 abc123", url: "u2" },
  ];
  assert.equal(pickRun(runs, "abc123").databaseId, 2);
  assert.equal(pickRun(runs, "zzz"), null);
});

test("each failed publish step prints the state left behind and a recovery", () => {
  assert.match(recoveryMessage("tag", params), /Nothing was pushed/);
  const push = recoveryMessage("push-tag", params);
  assert.match(push, /exists locally.*git tag -d native-v0\.40\.5/s);
  assert.match(push, /gh release create native-v0\.40\.5/);
  const release = recoveryMessage("release", params);
  assert.match(release, /is on origin.*gh release view native-v0\.40\.5/s);
  assert.match(release, /gh release create native-v0\.40\.5/);
  assert.match(release, /never replace an uploaded file/);
  const dispatch = recoveryMessage("dispatch", params);
  assert.match(dispatch, /gh workflow run native-release-monoptah\.yml .*tag=native-v0\.40\.5/);
  assert.match(dispatch, /safe to repeat/);
  // With an early run every step names it and the exact commands.
  const withEarly = { ...params, early: { id: 4242, url: "https://example.test/runs/4242" } };
  assert.match(recoveryMessage("tag", withEarly), /gh run cancel 4242 --repo hhoangg\/zptah/);
  const pushE = recoveryMessage("push-tag", withEarly);
  assert.match(pushE, /cancel the early run: gh run cancel 4242/);
  assert.match(pushE, /early CI run https:\/\/example\.test\/runs\/4242 is still waiting.*120 minutes.*gh workflow run native-release-monoptah\.yml --repo hhoangg\/zptah --ref main -f tag=native-v0\.40\.5/s);
  assert.match(recoveryMessage("release", withEarly), /still waiting for the release and the macOS files/);
  assert.match(recoveryMessage("dispatch", withEarly), /early run .*4242.*gh run cancel 4242/s);
  assert.equal(formatCommand({ command: "gh", args: ["a b", "c"] }), 'gh "a b" c');
});

test("the CLI refuses bad input before touching anything", () => {
  const script = `${root}scripts/native-release-macos-local.mjs`;
  const bad = spawnSync(process.execPath, [script, "1.2"], { encoding: "utf8" });
  assert.notEqual(bad.status, 0);
  assert.match(bad.stderr, /plain native release version/);
  const none = spawnSync(process.execPath, [script], { encoding: "utf8" });
  assert.notEqual(none.status, 0);
  assert.match(none.stderr, /usage/);
});

test("an interrupt message names the step and how to continue", () => {
  assert.match(interruptedMessage(null, params), /Nothing was tagged/);
  const m = interruptedMessage("push-tag", params);
  assert.match(m, /Interrupted during the push-tag step/);
  assert.match(m, /git tag -d native-v0\.40\.5/);
});

// A fake io that records every command, so the tests can check the order.
const SIGNING_SHA = "836CA8AA6AB393A7E0356223551C62BED7D95E45";
function fakeIo({ files = true, headAfter = SHA, dirtyAfter = "", failOn = null, cleanupFails = false, docs = docsNotes, ciRuns = [[run("completed", "success")]], early = {}, macos = {} } = {}) {
  // Options of the early workflow run: dispatchFails, findable, cancelFails, statusAfterRelease.
  // view(id, call) and jobs(id, call) override the status and the job count of a run.
  // jobList(id, call) overrides the job list, advance maps a command prefix to the ms it takes,
  // signalAtSleep makes the n-th sleep deliver SIGINT to the active handlers.
  let { dispatchFails = 0, findable = true, cancelFails = false, statusAfterRelease = "in_progress", view = null, jobs = null, jobList = null, advance = {}, signalAtSleep = 0, signalName = "SIGINT", viewFails = null } = early;
  // Options of the macOS check run (native-macos.yml): runs (existing runs for HEAD, oldest first,
  // as { status, conclusion }; default one green run), dispatchFails, hidden (the new run is not
  // listed), remoteMain (what git ls-remote says), view(id, call) (override of a run's state; a
  // dispatched run is green by default).
  const { runs: macosInitial = [{ status: "completed", conclusion: "success" }], dispatchFails: macosDispatchFails = false, hidden: macosHidden = false, remoteMain = SHA, view: macosView = null, jobs: macosJobs = null } = macos;
  const macosRuns = macosInitial.map((r, i) => ({ databaseId: 7000 + i, headSha: SHA, headBranch: "main", event: "workflow_dispatch", createdAt: r.ageMs !== undefined ? new Date(-r.ageMs).toISOString() : `2026-11-29T00:00:0${i}Z`, url: `https://example.test/macos/${7000 + i}`, ...r, initial: true }));
  const macosDispatched = [];
  const handlers = [];
  const exits = [];
  let sleeps = 0;
  const dispatched = [];
  const cancelled = new Set();
  const calls = {};
  const countCall = (name, id) => (calls[`${name}${id}`] = (calls[`${name}${id}`] ?? 0) + 1);
  let ids = 0;
  const events = [];
  const logs = [];
  const texts = {};
  let clock = 0;
  let ciReads = 0;
  let revParses = 0;
  let statuses = 0;
  const table = {
    "xcrun --sdk macosx --show-sdk-version": { status: 0, stdout: "26.2\n" },
    "xcrun metal --version": { status: 0 },
    "rustc -V": { status: 0, stdout: "rustc 1.90.0\n" },
    "security find-identity -p codesigning": {
      status: 0,
      stdout: `  1) ${SIGNING_SHA} "Monoptah Native Release Signing" (CSSMERR_TP_NOT_TRUSTED)\n     1 identities found\n`,
    },
  };
  const base = fakeRun();
  const names = assetNames(V);
  const io = {
    platform: "darwin",
    arch: "arm64",
    env: { PATH: "/bin", MONOPTAH_NATIVE_SIGNING_IDENTITY: SIGNING_SHA },
    capture(command, args) {
      const key = [command, ...args].join(" ");
      events.push(`capture ${key}`);
      if (key in table) return { stdout: "", stderr: "", ...table[key] };
      if (key === "git remote get-url origin") return { status: 0, stdout: "git@github.com:hhoangg/zptah.git\n", stderr: "" };
      if (key === "git rev-parse HEAD") {
        revParses += 1;
        // The first read is the precondition; later ones are rechecks.
        return { status: 0, stdout: `${revParses === 1 ? SHA : headAfter}\n`, stderr: "" };
      }
      if (key === "git status --porcelain --untracked-files=no") {
        statuses += 1;
        return { status: 0, stdout: statuses === 1 ? "" : dirtyAfter, stderr: "" };
      }
      if (key === "git ls-remote origin refs/heads/main") return { status: 0, stdout: `${remoteMain}\trefs/heads/main\n`, stderr: "" };
      if (command === "gh" && args[0] === "workflow" && args[2] === MACOS_WORKFLOW_FILE) {
        if (macosDispatchFails) return { status: 1, stdout: "", stderr: "HTTP 403 no write access" };
        const id = 7000 + macosRuns.length;
        macosRuns.push({ databaseId: id, headSha: SHA, headBranch: "main", event: "workflow_dispatch", createdAt: `2026-11-29T01:00:${String(macosRuns.length).padStart(2, "0")}Z`, url: `https://example.test/macos/${id}`, status: "queued", conclusion: null, hiddenRun: macosHidden });
        macosDispatched.push(id);
        return { status: 0, stdout: "", stderr: "" };
      }
      if (command === "gh" && args[0] === "run" && args[1] === "list" && args.includes(MACOS_WORKFLOW_FILE)) {
        const sha = args[args.indexOf("--commit") + 1];
        const list = macosRuns.filter((r) => !r.hiddenRun && r.headSha === sha).reverse();
        return { status: 0, stdout: JSON.stringify(list), stderr: "" };
      }
      if (command === "gh" && args[0] === "run" && args[1] === "view" && Number(args[2]) >= 7000) {
        const id = Number(args[2]);
        const n = countCall("view", id);
        const found = macosRuns.find((r) => r.databaseId === id);
        if (args.includes("jobs")) {
          const jobs = macosJobs ? macosJobs(id, n) : found.jobs ?? [{ name: "macOS check", status: "completed", conclusion: "success" }];
          return jobs === null ? { status: 1, stdout: "", stderr: "HTTP 502" } : { status: 0, stdout: JSON.stringify({ jobs }), stderr: "" };
        }
        let state;
        if (cancelled.has(id)) state = { status: "completed", conclusion: "cancelled" };
        else if (macosView) state = macosView(id, n);
        else state = found.initial ? { status: found.status, conclusion: found.conclusion } : { status: "completed", conclusion: "success" };
        return { status: 0, stdout: JSON.stringify(state), stderr: "" };
      }
      if (command === "gh" && args[0] === "workflow") {
        if (dispatchFails > 0) {
          dispatchFails -= 1;
          return { status: 1, stdout: "", stderr: "HTTP 422 workflow not found" };
        }
        dispatched.push(args.find((a) => a.startsWith("request_id=")).slice("request_id=".length));
        return { status: 0, stdout: "", stderr: "" };
      }
      if (command === "gh" && args[0] === "run" && args[1] === "list") {
        const list = findable
          ? dispatched.map((id, i) => ({
              databaseId: 4242 + i,
              displayTitle: `Native release native-v${V} ${id}`,
              status: "queued",
              url: `https://example.test/runs/${4242 + i}`,
            }))
          : [];
        return { status: 0, stdout: JSON.stringify(list), stderr: "" };
      }
      if (command === "gh" && args[0] === "run" && args[1] === "view") {
        const id = Number(args[2]);
        const n = countCall("view", id);
        if (viewFails && viewFails(id, n)) return { status: 1, stdout: "", stderr: "HTTP 502" };
        let state;
        if (cancelled.has(id)) state = { status: "completed", conclusion: "cancelled" };
        else if (view) state = view(id, n);
        else {
          const status = id === 4242 ? statusAfterRelease : "in_progress";
          state = { status, conclusion: status === "completed" ? "failure" : null };
        }
        return { status: 0, stdout: JSON.stringify(state), stderr: "" };
      }
      if (command === "gh" && args[0] === "api" && /\/actions\/runs\/\d+\/jobs$/.test(args[1])) {
        const id = Number(/runs\/(\d+)\/jobs/.exec(args[1])[1]);
        const count = jobs ? jobs(id, countCall("jobs", id)) : 3;
        if (args[3].includes("name:")) {
          const list = jobList
            ? jobList(id, countCall("jobList", id))
            : count === 0
              ? []
              : [
                  { name: "Plan the release", status: "completed", conclusion: "success" },
                  { name: "Wait for the macOS files and CI", status: "in_progress", conclusion: null },
                ];
          return { status: 0, stdout: JSON.stringify(list), stderr: "" };
        }
        return { status: 0, stdout: `${count}\n`, stderr: "" };
      }
      if (command === "gh" && args[0] === "run" && args[1] === "cancel") {
        if (cancelFails) return { status: 1, stdout: "", stderr: "HTTP 403" };
        cancelled.add(Number(args[2]));
        return { status: 0, stdout: "", stderr: "" };
      }
      if (command === "gh" && args[0] === "api" && args[1] === ciRunsPath(SHA)) {
        const answer = ciRuns[Math.min(ciReads, ciRuns.length - 1)];
        ciReads += 1;
        return answer.error !== undefined
          ? { status: 1, stdout: "", stderr: answer.error }
          : { status: 0, stdout: JSON.stringify(Array.isArray(answer) ? { total: answer.length, runs: answer } : answer), stderr: "" };
      }
      return base(command, args);
    },
    visible(command, args) {
      const key = [command, ...args].join(" ");
      events.push(`visible ${key}`);
      for (const [prefix, ms] of Object.entries(advance)) if (key.startsWith(prefix)) clock += ms;
      if (failOn && key.startsWith(failOn)) {
        if (failOn === "interrupt") throw new InterruptedError("SIGINT");
        throw new Error(`${key} failed (exit 1)`);
      }
    },
    readText: (path) => (path === NOTES_FILE ? docs : path === HOST_RELEASE_FILE ? GOOD_PIN : read(path)),
    exists: () => true,
    listDir: () => (files ? ["artifacts-macos-aarch64.json", names.updater, names.zip, names.sha256] : []),
    makeTempDir: () => "/tmp/out",
    removeDir: (dir) => events.push(`remove ${dir}`),
    removeBuiltApp: () => {
      events.push("removeBuiltApp");
      if (cleanupFails) throw new Error("EBUSY");
    },
    writeText: (path, text) => {
      texts[path] = text;
      events.push(`writeText ${path}`);
    },
    randomId: () => `req-${++ids}`,
    now: () => clock,
    sleep: async (ms) => {
      clock += ms;
      events.push("sleep");
      sleeps += 1;
      if (signalAtSleep && sleeps === signalAtSleep) for (const handler of [...handlers]) handler(signalName);
    },
    onInterrupt: (handler) => {
      handlers.push(handler);
      events.push("onInterrupt");
      return () => {
        handlers.splice(handlers.indexOf(handler), 1);
        events.push("offInterrupt");
      };
    },
    exit: (code) => {
      exits.push(code);
      throw new Error(`exit ${code}`);
    },
    log: (text) => logs.push(text),
  };
  return { io, events, logs, texts, dispatched, macosDispatched, handlers, exits };
}
const visible = (events) => events.filter((e) => e.startsWith("visible ")).map((e) => e.slice(8));

test("runRelease: preconditions, toolchain, macOS run, build, package, recheck, then publish in order", async () => {
  const { io, events } = fakeIo();
  const result = await runRelease([V], io);
  assert.equal(result.dryRun, false);
  const at = (prefix) => events.findIndex((e) => e.startsWith(prefix));
  const order = [
    "capture git fetch origin",
    "capture xcrun --sdk",
    "capture xcrun metal",
    "capture rustc -V",
    "capture gh run list --repo hhoangg/zptah --workflow native-macos.yml",
    "visible cargo build",
    "visible " + process.execPath,
  ].map(at);
  assert.ok(order.every((i) => i >= 0), JSON.stringify(order));
  assert.deepEqual([...order].sort((a, b) => a - b), order);
  // After packaging: a fresh HEAD and tree read, then the four publish commands.
  const packaged = at("visible " + process.execPath);
  const publish = visible(events).slice(-3);
  assert.deepEqual(publish.map((c) => c.split(" ").slice(0, 2).join(" ")), ["git tag", "git push", "gh release"]);
  const tagAt = at("visible git tag");
  const lastHeadRead = events.map((e, i) => (e === "capture git rev-parse HEAD" ? i : -1)).filter((i) => i >= 0).pop();
  assert.ok(packaged < lastHeadRead && lastHeadRead < tagAt);
  // The tag uses the commit that was verified.
  assert.equal(publish[0], `git tag native-v${V} ${SHA}`);
  assert.ok(events.includes("remove /tmp/out"));
  // Nothing before the tag ran a publishing command, and nothing ran the old local native:check.
  assert.ok(!visible(events).slice(0, -3).some((c) => /^(git tag|git push|gh )/.test(c)));
  assert.ok(!visible(events).some((c) => c.includes("native:check")));
});

test("runRelease fails before dispatching anything when the signing identity is missing or not listed", async () => {
  for (const [identity, message] of [
    [undefined, /MONOPTAH_NATIVE_SIGNING_IDENTITY is not set.*setup-native-signing-identity\.sh/s],
    ["1111111111111111111111111111111111111111", /not in the keychain search list/],
  ]) {
    for (const args of [[V], [V, "--dry-run"]]) {
      const { io, events } = fakeIo();
      if (identity === undefined) delete io.env.MONOPTAH_NATIVE_SIGNING_IDENTITY;
      else io.env.MONOPTAH_NATIVE_SIGNING_IDENTITY = identity;
      await assert.rejects(runRelease(args, io), message);
      assert.ok(!events.some((e) => e.startsWith("capture gh workflow") || e.startsWith("visible ")), "nothing ran");
    }
  }
});

test("runRelease preflight rejects a common name that matches several identities", async () => {
  const { io, events } = fakeIo();
  io.env.MONOPTAH_NATIVE_SIGNING_IDENTITY = "Monoptah Native Release Signing";
  const capture = io.capture;
  io.capture = (command, args) =>
    command === "security"
      ? {
          status: 0,
          stdout: `  1) ${SIGNING_SHA} "Monoptah Native Release Signing" (X)\n  2) ${"2".repeat(40)} "Monoptah Native Release Signing" (X)\n`,
          stderr: "",
        }
      : capture(command, args);
  await assert.rejects(runRelease([V], io), /matches 2 identities/);
  assert.ok(!events.some((e) => e.startsWith("visible ")));
});

test("runRelease --dry-run performs no publish command and leaves the files", async () => {
  const { io, events } = fakeIo();
  const result = await runRelease([V, "--dry-run"], io);
  assert.equal(result.dryRun, true);
  assert.ok(visible(events).every((c) => !/^(git tag|git push|gh )/.test(c)));
  assert.ok(!events.some((e) => e.startsWith("remove ")));
  assert.equal(visible(events).length, 2); // cargo build, package
});

test("runRelease refuses to tag when HEAD moved or the tree got dirty during the build", async () => {
  const moved = fakeIo({ headAfter: "d".repeat(40) });
  await assert.rejects(runRelease([V], moved.io), /HEAD moved from aaaaaaaaaaaa to dddddddddddd.*Nothing was tagged/s);
  assert.ok(!visible(moved.events).some((c) => /^(git tag|git push|gh )/.test(c)));
  const dirty = fakeIo({ dirtyAfter: " M src/x.ts" });
  await assert.rejects(runRelease([V], dirty.io), /tracked changes after the build.*src\/x\.ts/s);
  assert.ok(!visible(dirty.events).some((c) => /^(git tag|git push|gh )/.test(c)));
});

test("runRelease: off Apple silicon, bad files and failures stop early", async () => {
  const intel = fakeIo();
  intel.io.arch = "x64";
  await assert.rejects(runRelease([V], intel.io), /Apple silicon/);
  assert.equal(intel.events.length, 0);
  await assert.rejects(runRelease([V], fakeIo({ files: false }).io), /exactly one file matching/);
  const sdk = fakeIo();
  const capture = sdk.io.capture;
  sdk.io.capture = (c, a) => (a[0] === "--sdk" ? { status: 0, stdout: "15.5\n", stderr: "" } : capture(c, a));
  await assert.rejects(runRelease([V], sdk.io), /pre-macOS 26/);
  // The toolchain checks run before anything else.
  assert.ok(!visible(sdk.events).some((c) => c.startsWith("npm")));
});

test("runRelease: a failure or Ctrl-C in the publish phase prints the recovery for that step", async () => {
  const pushFail = fakeIo({ failOn: "git push" });
  await assert.rejects(runRelease([V], pushFail.io), /git push .* failed.*exists locally.*git tag -d native-v0\.40\.5/s);
  assert.ok(!visible(pushFail.events).some((c) => c.startsWith("gh ")));
  const cancelled = fakeIo();
  const visibleFn = cancelled.io.visible;
  cancelled.io.visible = (c, a, e) => {
    if (c === "gh" && a[0] === "release") throw new InterruptedError("SIGINT");
    return visibleFn(c, a, e);
  };
  await assert.rejects(
    runRelease([V], cancelled.io),
    (error) => error.interrupted === true && /Interrupted \(SIGINT\).*Interrupted during the release step.*gh release view native-v0\.40\.5/s.test(error.message),
  );
  // Ctrl-C before publishing says nothing was changed (the error is not wrapped).
  const early = fakeIo({ failOn: "interrupt" });
  early.io.visible = () => {
    throw new InterruptedError("SIGINT");
  };
  await assert.rejects(runRelease([V], early.io), (error) => error.interrupted === true && !/recover/i.test(error.message));
});

test("a child killed by a signal is an interrupt, a plain failure is not", () => {
  const cmd = { command: "git", args: ["push"] };
  assert.equal(failureOf({ status: 0 }, cmd), null);
  const killed = failureOf({ status: null, signal: "SIGINT" }, cmd);
  assert.equal(killed.interrupted, true);
  assert.match(killed.message, /Interrupted \(SIGINT\)/);
  const failed = failureOf({ status: 2 }, cmd);
  assert.equal(failed.interrupted, undefined);
  assert.match(failed.message, /git push failed \(exit 2\)/);
  assert.match(failureOf({ error: new Error("ENOENT") }, cmd).message, /Could not run git: ENOENT/);
});

test("runRelease generates the notes, prints them, writes them to the release dir and uses that file", async () => {
  const { io, events, logs, texts } = fakeIo();
  await runRelease([V], io);
  const text = texts[NOTES_OUT];
  assert.ok(text.startsWith(`# zptah ${V}\n\nBody\n\n## Changes since 0.40.4`));
  assert.match(text, /### Features\n\n- New panel \(#7\)/);
  assert.match(text, /### Fixes\n\n- Y is fixed \(#8\)/);
  assert.ok(logs.join("\n").includes("- New panel (#7)"));
  const release = visible(events).find((c) => c.startsWith("gh release create"));
  assert.ok(release.endsWith(`--notes-file ${NOTES_OUT}`));
  assert.ok(events.indexOf(`writeText ${NOTES_OUT}`) < events.findIndex((e) => e.startsWith("visible git tag")));
});

test("runRelease --dry-run prints the notes and no longer needs a notes heading for this version", async () => {
  const { io, logs, texts } = fakeIo({ docs: "# zptah 0.40.4\n\nOld notes\n" });
  await runRelease([V, "--dry-run"], io);
  const out = logs.join("\n");
  assert.ok(out.includes(`# zptah ${V}`) && out.includes("- New panel (#7)"));
  assert.match(out, /Ignoring docs\/native\/monoptah-release-notes\.md.*0\.40\.4/);
  assert.ok(!texts[NOTES_OUT].includes("Old notes"));
});

test("runRelease --notes adds highlights and --since overrides the start", async () => {
  const { io, texts } = fakeIo();
  const readText = io.readText;
  io.readText = (path) => (path === "hl.md" ? "# x\n\nHand written\n" : readText(path));
  const capture = io.capture;
  io.capture = (c, a) =>
    a[0] === "rev-parse" && a[3] === "native-v0.40.4^{commit}"
      ? { status: 0, stdout: "", stderr: "" }
      : capture(c, a);
  await runRelease([V, "--dry-run", "--notes", "hl.md", "--since", "native-v0.40.4"], io);
  assert.match(texts[NOTES_OUT], /^# zptah 0\.40\.5\n\nHand written\n\n## Changes since 0\.40\.4/);
});

test("runRelease stops before the long checks when a PR cannot be read", async () => {
  const { io, events } = fakeIo();
  const capture = io.capture;
  io.capture = (c, a) => (c === "gh" && a[1]?.includes("/pulls/7") ? { status: 1, stdout: "", stderr: "HTTP 401" } : capture(c, a));
  await assert.rejects(runRelease([V], io), /Could not read pull request #7/);
  assert.equal(visible(events).length, 0);
  assert.ok(!events.some((e) => e.startsWith("capture xcrun")));
});

test("runRelease starts the build without waiting for CI, then waits right before tagging", async () => {
  const { io, events, logs } = fakeIo({
    ciRuns: [[], [run("queued")], [run("in_progress")], [run("completed", "success")]],
  });
  await runRelease([V], io);
  const ciReads = events.map((e, i) => (e === `capture gh api ${ciRunsPath(SHA)} --jq ${CI_RUNS_JQ}` ? i : -1)).filter((i) => i >= 0);
  assert.equal(ciReads.length, 4);
  const at = (prefix) => events.findIndex((e) => e.startsWith(prefix));
  assert.ok(Math.min(...ciReads) > at("visible " + process.execPath), "CI is read only after packaging");
  assert.ok(Math.max(...ciReads) < at("visible git tag"));
  assert.equal(events.filter((e) => e === "sleep").length, 3);
  assert.ok(logs.some((l) => /CI: waiting for native\.yml, 0 min elapsed: no native\.yml run found yet/.test(l)));
  assert.ok(logs.some((l) => /CI: waiting.*run 1 \(queued\) https:\/\/example\.test\/runs\/1/.test(l)));
  assert.ok(logs.some((l) => /CI: native\.yml passed/.test(l)));
});

test("runRelease does not tag when native.yml failed and names the run", async () => {
  const { io, events } = fakeIo({ ciRuns: [[run("completed", "failure", 77)]] });
  await assert.rejects(runRelease([V], io), /native\.yml did not succeed.*run 77 \(failure\) https:\/\/example\.test\/runs\/77.*Nothing was tagged/s);
  assert.ok(!visible(events).some((c) => /^(git tag|git push|gh )/.test(c)));
});

test("runRelease does not tag on a CI timeout and says how to continue", async () => {
  const { io, events } = fakeIo({ ciRuns: [[run("in_progress")]] });
  await assert.rejects(
    runRelease([V, "--ci-timeout", "2"], io),
    /did not finish within 2 minutes.*Nothing was tagged.*Run this script again when CI is done.*--ci-timeout/s,
  );
  assert.ok(!visible(events).some((c) => /^(git tag|git push|gh )/.test(c)));
  assert.equal(events.filter((e) => e === "sleep").length, 4); // 2 min at 30 s
});

test("waitForCi tolerates a few failed reads and gives up after five in a row", async () => {
  const flaky = fakeIo({ ciRuns: [{ error: "HTTP 502" }, { error: "HTTP 502" }, [run("completed", "success")]] });
  await waitForCi(flaky.io, SHA, 10);
  assert.ok(flaky.logs.some((l) => /could not read the runs \(HTTP 502\)/.test(l)));
  const broken = fakeIo({ ciRuns: [{ error: "HTTP 401" }] });
  await assert.rejects(waitForCi(broken.io, SHA, 10), /five times in a row: HTTP 401.*Nothing was tagged/s);
  assert.equal(CI_POLL_MS, 30_000);
});

test("runRelease --dry-run prints the CI state once and never waits", async () => {
  const { io, events, logs } = fakeIo({ ciRuns: [[run("in_progress")]] });
  await runRelease([V, "--dry-run"], io);
  assert.equal(events.filter((e) => e === "sleep").length, 0);
  assert.equal(events.filter((e) => e.startsWith("capture gh api") && e.includes("/workflows/native.yml/runs")).length, 1);
  assert.ok(logs.some((l) => /CI state of native\.yml for aaaaaaaaaaaa: pending, run 1 \(in_progress\)/.test(l)));
});

test("runRelease --dry-run never tags, pushes, creates a release, dispatches or cancels a run", async () => {
  const { io, events } = fakeIo();
  await runRelease([V, "--dry-run"], io);
  const all = events.filter((e) => e.startsWith("visible ") || e.startsWith("capture ")).map((e) => e.replace(/^\w+ /, ""));
  for (const forbidden of [/^git tag (?!--list)/, /^git push/, /^gh release/, /^gh workflow/, /^gh run cancel/])
    assert.ok(!all.some((c) => forbidden.test(c)), String(forbidden));
});

const indexOf = (events, prefix) => events.findIndex((e) => e.startsWith(prefix));
const cmds = (events) => events.filter((e) => e.startsWith("capture gh ") || e.startsWith("visible ")).map((e) => e.replace(/^\w+ /, ""));

test("the early run is dispatched after the toolchain checks and before the build, with the commit and a request id", async () => {
  const { io, events, logs, dispatched } = fakeIo();
  await runRelease([V], io);
  const dispatch = indexOf(events, "capture gh workflow run");
  assert.ok(indexOf(events, "capture rustc -V") < dispatch && dispatch < indexOf(events, "visible cargo build"));
  assert.ok(events[dispatch].endsWith(`-f tag=native-v${V} -f sha=${SHA} -f request_id=req-1`));
  assert.deepEqual(dispatched, ["req-1"]);
  assert.ok(logs.some((l) => l.includes("Early CI run") && l.includes("https://example.test/runs/4242")));
});

test("after the release is created a running early run continues and no second run is dispatched", async () => {
  const { io, events, dispatched } = fakeIo({ early: { statusAfterRelease: "queued" } });
  await runRelease([V], io);
  assert.deepEqual(dispatched, ["req-1"]);
  assert.ok(events.findLastIndex((e) => e.startsWith("capture gh run view 4242")) > indexOf(events, "visible gh release create"));
  assert.ok(!cmds(events).some((c) => c.startsWith("gh run cancel")));
});

test("a finished early run is replaced by a fresh dispatch after the release is created", async () => {
  const { io, events, dispatched } = fakeIo({ early: { statusAfterRelease: "completed" } });
  await runRelease([V], io);
  assert.deepEqual(dispatched, ["req-1", "req-2"]);
  const fresh = events.findLastIndex((e) => e.startsWith("capture gh workflow run"));
  assert.ok(fresh > indexOf(events, "visible gh release create"));
  assert.ok(events[fresh].endsWith(`-f tag=native-v${V} -f sha=${SHA} -f request_id=req-2`));
});

test("without an early run (dispatch refused or run not found) the workflow is dispatched after the release", async () => {
  const refused = fakeIo({ early: { dispatchFails: 1 } });
  await runRelease([V], refused.io);
  assert.ok(refused.logs.some((l) => /could not start the early CI run \(HTTP 422/.test(l)));
  assert.deepEqual(refused.dispatched, ["req-2"]);
  // A refusal of the fresh dispatch too is an error with the manual command.
  const always = fakeIo({ early: { dispatchFails: 2 } });
  const err = await runRelease([V], always.io).catch((e) => e);
  assert.match(err.message, /Could not dispatch native-release-monoptah\.yml: HTTP 422.*safe to repeat.*gh workflow run native-release-monoptah\.yml --repo hhoangg\/zptah --ref main -f tag=native-v0\.40\.5/s);
  assert.match(err.message, /safe to repeat/);
  const lost = fakeIo({ early: { findable: false } });
  await runRelease([V], lost.io);
  assert.ok(lost.logs.some((l) => /could not be found in the run list/.test(l)));
  assert.equal(lost.dispatched.length, 2); // early (not found) and the fresh one
});

test("a failure before the tag cancels the early run and says so", async () => {
  const failed = fakeIo({ failOn: "cargo build" });
  await assert.rejects(runRelease([V], failed.io), /cargo build .* failed.*early CI run https:\/\/example\.test\/runs\/4242 was cancelled/s);
  assert.ok(cmds(failed.events).includes("gh run cancel 4242 --repo hhoangg/zptah"));
  const pack = fakeIo({ failOn: process.execPath });
  await assert.rejects(runRelease([V], pack.io), /was cancelled/);
  const moved = fakeIo({ headAfter: "d".repeat(40) });
  await assert.rejects(runRelease([V], moved.io), /HEAD moved.*was cancelled/s);
  const ci = fakeIo({ ciRuns: [[run("completed", "failure", 9)]] });
  await assert.rejects(runRelease([V], ci.io), /native\.yml did not succeed.*was cancelled/s);
  const timeout = fakeIo({ ciRuns: [[run("queued")]] });
  await assert.rejects(runRelease([V, "--ci-timeout", "1"], timeout.io), /did not finish.*was cancelled/s);
  for (const f of [pack, moved, ci, timeout]) assert.ok(cmds(f.events).includes("gh run cancel 4242 --repo hhoangg/zptah"));
  assert.ok(!cmds(failed.events).some((c) => /^(git tag|git push|gh release)/.test(c)));
});

test("when the early run cannot be cancelled the exact command is printed", async () => {
  const { io } = fakeIo({ failOn: "cargo build", early: { cancelFails: true } });
  await assert.rejects(runRelease([V], io), /could not be cancelled \(HTTP 403\)\. Cancel it: gh run cancel 4242 --repo hhoangg\/zptah.*120 minute wait/s);
});

test("a failed git tag cancels the early run, a failed push keeps it and says how to continue", async () => {
  const tagFail = fakeIo({ failOn: "git tag" });
  await assert.rejects(runRelease([V], tagFail.io), /was cancelled.*Nothing was pushed/s);
  assert.ok(cmds(tagFail.events).includes("gh run cancel 4242 --repo hhoangg/zptah"));
  const pushFail = fakeIo({ failOn: "git push" });
  await assert.rejects(
    runRelease([V], pushFail.io),
    /git tag -d native-v0\.40\.5.*cancel the early run: gh run cancel 4242.*still waiting.*gh workflow run native-release-monoptah\.yml/s,
  );
  assert.ok(!cmds(pushFail.events).some((c) => c.startsWith("gh run cancel")));
});

test("no step before the tag ever runs a publishing command or cancels in a successful run", async () => {
  const { io, events } = fakeIo({ early: { statusAfterRelease: "queued" } });
  await runRelease([V], io);
  const tagAt = indexOf(events, "visible git tag");
  assert.ok(!events.slice(0, tagAt).some((e) => /^(visible|capture) (git push|gh release|gh run cancel)/.test(e)));
});

test("the workflow builds from the planned commit and publishes only after await-release", () => {
  const workflow = read(`.github/workflows/${WORKFLOW_FILE}`);
  const job = (name) => {
    const start = workflow.indexOf(`\n  ${name}:\n`);
    assert.ok(start >= 0, name);
    const next = /\n  [a-z-]+:\n/.exec(workflow.slice(start + 1));
    return workflow.slice(start, next ? start + 1 + next.index : undefined);
  };
  for (const name of ["package", "package-rpm", "await-release"])
    assert.ok(job(name).includes("ref: ${{ needs.plan.outputs.sha }}"), name);
  const publish = job("publish");
  assert.match(publish, /needs: \[plan, package, package-rpm, await-release\]/);
  assert.match(publish, /needs\.await-release\.result == 'success'/);
  assert.ok(publish.includes("needs.await-release.outputs.reuse"));
  assert.ok(!publish.includes("needs.plan.outputs.reuse"));
  assert.match(publish, /git rev-parse HEAD[\s\S]*PLAN_SHA/);
  // Only publish sees the signing key.
  for (const name of ["plan", "package", "package-rpm", "await-release", "homebrew"]) assert.ok(!job(name).includes("TAURI_SIGNING") && !job(name).includes("UPDATER_SIGNING"), name);
  assert.match(publish, /TAURI_SIGNING_PRIVATE_KEY: \$\{\{ secrets\.UPDATER_SIGNING_KEY \}\}/);
  assert.match(publish, /TAURI_SIGNING_PRIVATE_KEY_PASSWORD: \$\{\{ secrets\.UPDATER_SIGNING_KEY_PASSWORD \}\}/);
  assert.ok(!job("await-release").includes("contents: write"));
});

const MIN = 60_000;

test("isStuck: queued with 0 jobs for more than the limit, nothing else", () => {
  const queued = { status: "queued" };
  assert.equal(isStuck(queued, 0, 0, 10 * MIN + 1), true);
  assert.equal(isStuck(queued, 0, 0, 10 * MIN), false); // not "more than"
  assert.equal(isStuck(queued, 0, 0, 5 * MIN), false);
  assert.equal(isStuck(queued, 1, 0, 60 * MIN), false); // has a job
  assert.equal(isStuck(queued, null, 0, 60 * MIN), false); // unknown count
  assert.equal(isStuck({ status: "in_progress" }, 0, 0, 60 * MIN), false);
  assert.equal(isStuck({ status: "pending" }, 0, 0, 60 * MIN), false); // waits for its concurrency group
  assert.equal(isStuck({ status: "completed" }, 0, 0, 60 * MIN), false);
  assert.equal(isStuck(null, 0, 0, 60 * MIN), false);
  assert.equal(isStuck(queued, 0, 0, 3 * MIN, 2 * MIN), true); // custom limit
});


test("a run that stays stuck after the release is cancelled, confirmed and only then replaced", async () => {
  const { io, events, logs, dispatched } = fakeIo({
    early: {
      statusAfterRelease: "completed",
      // The first fresh run (id 4243) is stuck, the second (4244) starts.
      view: (id, n) => (id === 4242 ? { status: "completed", conclusion: "failure" } : id === 4243 ? { status: "queued", conclusion: null } : { status: "in_progress", conclusion: null }),
      jobs: (id) => (id === 4243 ? 0 : 3),
    },
  });
  // Re-dispatches 4242 is the early run (completed), 4243 the stuck fresh one.
  await runRelease([V], io);
  assert.deepEqual(dispatched, ["req-1", "req-2", "req-3"]);
  const cancel = events.indexOf("capture gh run cancel 4243 --repo hhoangg/zptah");
  const confirm = events.findIndex((e, i) => i > cancel && e.startsWith("capture gh run view 4243"));
  const redispatch = events.findLastIndex((e) => e.startsWith("capture gh workflow run"));
  assert.ok(cancel > 0 && confirm > cancel && redispatch > confirm);
  assert.ok(logs.some((l) => /New run 1 of 2: https:\/\/example\.test\/runs\/4244/.test(l)));
  assert.ok(events.filter((e) => e === "sleep").length >= 20); // 10 min at 30 s before it is called stuck
});

test("an unconfirmed cancel of a stuck run never dispatches another run and prints how to continue", async () => {
  const { io, dispatched } = fakeIo({
    early: {
      statusAfterRelease: "completed",
      view: (id) => (id === 4242 ? { status: "completed", conclusion: "failure" } : { status: "queued", conclusion: null }),
      jobs: (id) => (id === 4242 ? 3 : 0),
      cancelFails: true,
    },
  });
  await assert.rejects(
    runRelease([V], io),
    /cancel could not be confirmed.*no new run was dispatched.*gh run cancel 4243 --repo hhoangg\/zptah.*gh workflow run native-release-monoptah\.yml.*tag=native-v0\.40\.5/s,
  );
  assert.deepEqual(dispatched, ["req-1", "req-2"]);
});

test("after two replacements that are stuck too the script stops and says what to do", async () => {
  const { io, dispatched } = fakeIo({
    early: {
      statusAfterRelease: "completed",
      view: (id) => (id === 4242 ? { status: "completed", conclusion: "failure" } : { status: "queued", conclusion: null }),
      jobs: (id) => (id === 4242 ? 3 : 0),
    },
  });
  // Every fresh run is cancelled for real by the fake, so the confirmation works.
  const capture = io.capture;
  const cancelled = new Set();
  io.capture = (c, a) => {
    if (c === "gh" && a[0] === "run" && a[1] === "cancel") cancelled.add(Number(a[2]));
    if (c === "gh" && a[0] === "run" && a[1] === "view" && cancelled.has(Number(a[2])))
      return { status: 0, stdout: JSON.stringify({ status: "completed", conclusion: "cancelled" }), stderr: "" };
    return capture(c, a);
  };
  await assert.rejects(runRelease([V], io), /2 new runs were already stuck too.*githubstatus.*gh workflow run native-release-monoptah\.yml/s);
  assert.equal(dispatched.length, 4); // early + fresh + 2 replacements
});

test("the workflow and native.yml give every job a timeout, and release runs are grouped per tag", () => {
  for (const file of ["native-release-monoptah.yml", "native.yml"]) {
    const text = read(`.github/workflows/${file}`);
    const jobsAt = text.indexOf("\njobs:\n");
    const names = [...text.slice(jobsAt).matchAll(/^  ([a-z][a-z0-9-]*):\s*$/gm)].map((m) => m[1]);
    assert.ok(names.length >= 6, file);
    for (const name of names) {
      const start = text.indexOf(`\n  ${name}:\n`, jobsAt);
      const next = text.slice(start + 1).search(/\n  [a-z][a-z0-9-]*:\s*\n/);
      const body = text.slice(start, next < 0 ? undefined : start + 1 + next);
      assert.match(body, /\n    timeout-minutes: \d+/, `${file}: ${name}`);
    }
  }
  const release = read(".github/workflows/native-release-monoptah.yml");
  assert.match(release, /^concurrency:\n  group: native-monoptah-release-\$\{\{ inputs\.tag \}\}\n  cancel-in-progress: false/m);
  assert.match(release, /  publish:[\s\S]*?\n    concurrency:\n      group: native-monoptah-publish\n      cancel-in-progress: false/);
});

test("the workflow gates on native.yml through ci-gate and never filters by status=success", () => {
  const workflow = read(".github/workflows/native-release-monoptah.yml");
  assert.ok(!workflow.includes("status=success"));
  assert.ok(!workflow.includes("workflows/native.yml/runs"));
  const plan = workflow.slice(workflow.indexOf("\n  plan:\n"), workflow.indexOf("\n  package:\n"));
  const await_ = workflow.slice(workflow.indexOf("\n  await-release:\n"), workflow.indexOf("\n  publish:\n"));
  assert.ok(plan.includes('node "$TOOLS/native-release-monoptah.mjs" ci-gate "$SHA"'));
  assert.ok(await_.includes('node "$TOOLS/native-release-monoptah.mjs" ci-gate "$PLAN_SHA"'));
  assert.ok(!ciRunsPath(SHA).includes("status="));
  assert.ok(ciRunsPath(SHA).endsWith("&per_page=100"));
});

test("the workflow runs its helper scripts from its own checkout and checks their exit status", () => {
  const workflow = read(".github/workflows/native-release-monoptah.yml");
  assert.ok(!/node scripts\/(native-release-monoptah|package-native-monoptah)\.mjs/.test(workflow));
  assert.ok(workflow.includes("path: release-tools"));
  assert.equal((workflow.match(/TOOLS: release-tools\/scripts/g) ?? []).length, 3);
  // No helper call sits inside a bare condition where its failure would be swallowed.
  assert.ok(!/\[\[ "\$\(node /.test(workflow));
  assert.ok(!/done < <\(node /.test(workflow));
});

const healthyJobs = [
  { name: "Plan the release", status: "completed", conclusion: "success" },
  { name: "Package linux", status: "in_progress", conclusion: null },
  { name: "Wait for the macOS files and CI", status: "in_progress", conclusion: null },
];
const stuckEarly = {
  view: (id) => (id === 4242 ? { status: "queued", conclusion: null } : { status: "in_progress", conclusion: null }),
  jobs: (id) => (id === 4242 ? 0 : 3),
};
const indexAfter = (events, from, prefix) => events.findIndex((e, i) => i > from && e.startsWith(prefix));

test("evaluateEarlyJobs: a failed, cancelled or timed out job, or a finished await-release, loses the run", () => {
  assert.equal(evaluateEarlyJobs(healthyJobs), null);
  assert.equal(evaluateEarlyJobs([]), null);
  for (const conclusion of ["failure", "cancelled", "timed_out"])
    assert.match(evaluateEarlyJobs([...healthyJobs, { name: "Package windows", status: "completed", conclusion }]), new RegExp(`Package windows" ${conclusion}`));
  assert.match(
    evaluateEarlyJobs([{ name: "Wait for the macOS files and CI", status: "completed", conclusion: "timed_out" }]),
    /timed_out/,
  );
  assert.equal(evaluateEarlyJobs([{ name: "Wait for the macOS files and CI", status: "queued", conclusion: null }]), null);
});

test("awaitLimitWarning and interruptActions are plain decisions", () => {
  assert.equal(awaitLimitWarning(10 * MIN, 60), null);
  assert.match(awaitLimitWarning(70 * MIN, 60), /at most 120 minutes.*70 minutes have passed.*--ci-timeout 60/);
  const early = { id: 4242 };
  assert.deepEqual(interruptActions({ tagPushed: false, early }), { cancel: early, recover: false });
  assert.deepEqual(interruptActions({ tagPushed: false, early: null }), { cancel: null, recover: false });
  assert.deepEqual(interruptActions({ tagPushed: true, early }), { cancel: null, recover: true });
});

test("a stuck early run is also caught after the build", async () => {
  const { io, events, dispatched } = fakeIo({ early: { ...stuckEarly, advance: { "cargo build": 15 * MIN } } });
  await runRelease([V], io);
  const build = indexOf(events, "visible cargo build");
  assert.ok(indexAfter(events, build, "capture gh run cancel 4242") > build);
  assert.deepEqual(dispatched, ["req-1", "req-2"]);
});

test("when the stuck early run cannot be confirmed cancelled the script goes on without it and prints the command", async () => {
  const { io, logs, dispatched } = fakeIo({ early: { ...stuckEarly, cancelFails: true, advance: { "cargo build": 15 * MIN } } });
  await runRelease([V], io);
  assert.ok(logs.some((l) => /Could not confirm that it was cancelled\. Continuing without an early run.*gh run cancel 4242 --repo hhoangg\/zptah/s.test(l)));
  // No replacement before the tag; the fresh run comes after the release.
  assert.deepEqual(dispatched, ["req-1", "req-2"]);
});

test("an early run with a failed job is cancelled before the tag and not replaced early", async () => {
  const failed = (id) => [...healthyJobs.slice(0, 1), { name: "Package windows", status: "completed", conclusion: "failure" }, healthyJobs[2]];
  const { io, events, dispatched, logs } = fakeIo({ early: { jobList: failed } });
  await runRelease([V], io);
  assert.ok(logs.some((l) => /is no use: its job "Package windows" failure/.test(l)));
  assert.ok(events.some((e) => e.startsWith("capture gh run cancel 4242")));
  assert.deepEqual(dispatched, ["req-1", "req-2"]);
  assert.ok(events.findLastIndex((e) => e.startsWith("capture gh workflow run")) > indexOf(events, "visible gh release create"));
});

test("after the release an early run that is in progress but has a failed job is cancelled, confirmed and replaced", async () => {
  // Healthy for the three checks before the tag, a failed Windows job by the time the release exists.
  const jobList = (id, n) => (id === 4242 && n >= 4 ? [healthyJobs[0], { name: "Package windows", status: "completed", conclusion: "failure" }, healthyJobs[2]] : healthyJobs);
  const { io, events, dispatched, logs } = fakeIo({ early: { jobList } });
  await runRelease([V], io);
  const release = indexOf(events, "visible gh release create");
  const cancel = indexAfter(events, release, "capture gh run cancel 4242");
  assert.ok(cancel > release);
  assert.ok(indexAfter(events, cancel, "capture gh run view 4242") > cancel);
  assert.deepEqual(dispatched, ["req-1", "req-2"]);
  assert.ok(events.findLastIndex((e) => e.startsWith("capture gh workflow run")) > cancel);
  assert.ok(logs.some((l) => /cannot be kept: its job "Package windows" failure/.test(l)));
  assert.ok(logs.some((l) => /^Run: https:\/\/example\.test\/runs\/4243 \(in_progress\)/.test(l)));
});

test("after the release a finished await-release job also replaces the early run", async () => {
  const jobList = (id, n) => (id === 4242 && n >= 4 ? [healthyJobs[0], { name: "Wait for the macOS files and CI", status: "completed", conclusion: "failure" }] : healthyJobs);
  const { io, dispatched } = fakeIo({ early: { jobList } });
  await runRelease([V], io);
  assert.deepEqual(dispatched, ["req-1", "req-2"]);
});

test("after the release an unconfirmed cancel of a lost early run dispatches nothing and says what to do", async () => {
  const jobList = (id, n) => (id === 4242 && n >= 4 ? [healthyJobs[0], { name: "Package windows", status: "completed", conclusion: "failure" }] : healthyJobs);
  const { io, dispatched } = fakeIo({ early: { jobList, cancelFails: true } });
  await assert.rejects(
    runRelease([V], io),
    /cannot be kept \(its job "Package windows" failure\) and its cancel could not be confirmed.*no new run was dispatched.*gh run cancel 4242 --repo hhoangg\/zptah.*gh workflow run native-release-monoptah\.yml/s,
  );
  assert.deepEqual(dispatched, ["req-1"]);
});

test("a long CI timeout warns that the early run may give up before the tag", async () => {
  const { io, logs } = fakeIo();
  await runRelease([V, "--ci-timeout", "130"], io);
  assert.ok(logs.some((l) => /Warning: the early run waits for the tag for at most 120 minutes.*--ci-timeout 130/s.test(l)));
});

test("Ctrl-C during the CI wait before the tag cancels the early run, prints it and exits 130", async () => {
  const { io, events, logs, exits } = fakeIo({ ciRuns: [[run("queued")]], early: { signalAtSleep: 1 } });
  await assert.rejects(runRelease([V], io), /exit 130/);
  assert.deepEqual(exits, [130]);
  assert.ok(events.includes("capture gh run cancel 4242 --repo hhoangg/zptah"));
  assert.ok(logs.some((l) => /Interrupted \(SIGINT\)\..*was cancelled.*Nothing was tagged, pushed or published/s.test(l)));
  assert.ok(!events.some((e) => /^visible (git tag|git push|gh release)/.test(e)));
});

test("Ctrl-C after the tag was pushed only prints the recovery and never cancels", async () => {
  // No early run is found, so the fresh dispatch after the release polls and sleeps: the 11th sleep.
  const { io, events, logs, exits } = fakeIo({ early: { findable: false, signalAtSleep: 11 } });
  await assert.rejects(runRelease([V], io), /exit 130/);
  assert.deepEqual(exits, [130]);
  assert.ok(!events.some((e) => e.startsWith("capture gh run cancel")));
  assert.ok(logs.some((l) => /Interrupted \(SIGINT\)\..*The tag native-v0\.40\.5 is on origin.*gh workflow run native-release-monoptah\.yml/s.test(l)));
});

test("the interrupt handler is only installed around waits and always removed", async () => {
  const { io, events } = fakeIo({ ciRuns: [[run("queued")], [run("completed", "success")]] });
  await runRelease([V], io);
  assert.equal(events.filter((e) => e === "onInterrupt").length, events.filter((e) => e === "offInterrupt").length);
  // Never active while a child process runs, except packaging: there the listener keeps
  // this process alive on Ctrl-C so the finally can remove the built bundle.
  let active = 0;
  for (const e of events) {
    if (e === "onInterrupt") active += 1;
    else if (e === "offInterrupt") active -= 1;
    else if (e.startsWith("visible ")) {
      if (e.includes(" scripts/package-native-monoptah.mjs ")) assert.equal(active, 1, e);
      else assert.equal(active, 0, e);
    }
  }
});

test("after the release a successful await-release job and a successful finished run are healthy", async () => {
  const jobList = (id, n) => (id === 4242 && n >= 4 ? [healthyJobs[0], { name: "Wait for the macOS files and CI", status: "completed", conclusion: "success" }] : healthyJobs);
  const kept = fakeIo({ early: { jobList } });
  await runRelease([V], kept.io);
  assert.deepEqual(kept.dispatched, ["req-1"]);
  assert.ok(!kept.events.some((e) => e.startsWith("capture gh run cancel")));
  assert.ok(evaluateEarlyJobs([{ name: "Wait for the macOS files and CI", status: "completed", conclusion: "success" }]) === null);
  assert.match(evaluateEarlyJobs([{ name: "Wait for the macOS files and CI", status: "completed", conclusion: "skipped" }]), /await-release job is completed \(skipped\)/);
  const done = fakeIo({ early: { view: (id) => (id === 4242 ? { status: "completed", conclusion: "success" } : { status: "in_progress", conclusion: null }) } });
  await runRelease([V], done.io);
  assert.deepEqual(done.dispatched, ["req-1"]);
});

test("after the release an unreadable run is kept with an explicit warning, shown again at the end", async () => {
  const { io, logs, dispatched, events } = fakeIo({ early: { viewFails: (id, n) => id === 4242 && n >= 4 } });
  await runRelease([V], io);
  const warning = "Could not verify the CI run; watch it: https://example.test/runs/4242";
  assert.equal(logs.filter((l) => l.includes(warning)).length, 2);
  assert.ok(logs.at(-2).includes(warning) || logs.at(-3).includes(warning));
  assert.deepEqual(dispatched, ["req-1"]);
  assert.ok(!events.some((e) => e.startsWith("capture gh run cancel")));
  // Three reads were tried, two sleeps between them.
  assert.equal(events.filter((e) => e.startsWith("capture gh run view 4242")).length >= 6, true);
});

test("SIGTERM exits 143, and after the tag the recovery names the known run instead of saying it did not start", async () => {
  const { io, logs, exits, events } = fakeIo({
    early: { view: (id) => (id === 4242 ? { status: "queued", conclusion: null } : { status: "in_progress", conclusion: null }), jobs: (id) => (id === 4242 ? 0 : 3), signalAtSleep: 1, signalName: "SIGTERM" },
  });
  await assert.rejects(runRelease([V], io), /exit 143/);
  assert.deepEqual(exits, [143]);
  assert.ok(!events.some((e) => e.startsWith("capture gh run cancel")));
  const text = logs.join("\n");
  assert.match(text, /Interrupted \(SIGTERM\)\..*The tag native-v0\.40\.5 is on origin\. The workflow run https:\/\/example\.test\/runs\/4242 is probably still going; check it: gh run view 4242 --repo hhoangg\/zptah.*another run is safe.*gh workflow run/s);
  assert.ok(!/did not start/.test(text));
});

test("the built app bundle is removed right after packaging: success, failure and dry run", async () => {
  const packAt = (events) => events.findIndex((e) => e.startsWith("visible ") && e.includes(" scripts/package-native-monoptah.mjs "));
  for (const argv of [[V], [V, "--dry-run"]]) {
    const { io, events } = fakeIo();
    await runRelease(argv, io);
    const at = events.indexOf("removeBuiltApp");
    assert.ok(at > packAt(events) && packAt(events) >= 0, argv.join(" "));
    assert.equal(events.filter((e) => e === "removeBuiltApp").length, 1);
    assert.ok(!events.slice(0, at).some((e) => e.startsWith("remove /tmp/out")), "the package dir stays");
  }
  const failed = fakeIo({ failOn: packageCommand(V, "/tmp/out").command });
  await assert.rejects(runRelease([V], failed.io), /package-native-monoptah/);
  assert.ok(failed.events.includes("removeBuiltApp"));
});

test("a failing cleanup never hides the packaging error and only warns after a good package step", async () => {
  const failed = fakeIo({ failOn: packageCommand(V, "/tmp/out").command, cleanupFails: true });
  await assert.rejects(runRelease([V], failed.io), (e) => /failed \(exit 1\)/.test(e.message) && /could not remove the built app bundle: EBUSY/.test(e.message));
  const sig = fakeIo({ failOn: "interrupt", cleanupFails: true });
  sig.io.visible = ((orig) => (c, a, env) => {
    if (c === packageCommand(V, "/tmp/out").command) throw new InterruptedError("SIGINT");
    return orig(c, a, env);
  })(sig.io.visible);
  await assert.rejects(runRelease([V], sig.io), (e) => e.interrupted === true && /could not remove/.test(e.message));
  const ok = fakeIo({ cleanupFails: true });
  const result = await runRelease([V, "--dry-run"], ok.io);
  assert.equal(result.dryRun, true);
  assert.ok(ok.logs.some((l) => /Warning: could not remove the built app bundle: EBUSY/.test(l)));
});

// ---- The macOS check run (native-macos.yml) ----------------------------------
const MACOS_DISPATCH = "gh workflow run native-macos.yml --repo hhoangg/zptah --ref main";
const macosDispatches = (events) => events.filter((e) => e === `capture ${MACOS_DISPATCH}`).length;
const macosCancels = (events) => events.filter((e) => /^capture gh run cancel 70\d\d /.test(e));
const green = { status: "completed", conclusion: "success" };
const failedRun = { status: "completed", conclusion: "failure" };

test("the macOS run queries and the manual command", () => {
  assert.equal(MACOS_WORKFLOW_FILE, "native-macos.yml");
  assert.equal(manualMacosDispatch(), MACOS_DISPATCH);
  assert.deepEqual(macosDispatchArgs().slice(0, 3), ["workflow", "run", "native-macos.yml"]);
  const args = macosRunListArgs(SHA);
  for (const [flag, value] of [["--workflow", "native-macos.yml"], ["--commit", SHA], ["--repo", "hhoangg/zptah"]])
    assert.equal(args[args.indexOf(flag) + 1], value, flag);
  // Dispatched and nightly runs both count, so the event is filtered after reading.
  assert.ok(!args.includes("--event"));
  assert.match(args[args.indexOf("--json") + 1], /headBranch.*event|event.*headBranch/);
});

test("readMacosRuns keeps only runs of the exact commit, newest first, and reports unreadable answers", () => {
  const list = [
    { databaseId: 1, status: "completed", conclusion: "failure", url: "u1", createdAt: "2026-11-29T00:00:00Z", headSha: SHA, headBranch: "main", event: "workflow_dispatch" },
    { databaseId: 2, status: "completed", conclusion: "success", url: "u2", createdAt: "2026-11-29T02:00:00Z", headSha: SHA, headBranch: "main", event: "schedule" },
    { databaseId: 3, status: "completed", conclusion: "success", url: "u3", createdAt: "2026-11-29T03:00:00Z", headSha: "b".repeat(40), headBranch: "main", event: "schedule" },
    { databaseId: 4, status: "completed", conclusion: "success", url: "u4", createdAt: "2026-11-29T04:00:00Z", headSha: SHA, headBranch: "feature", event: "workflow_dispatch" },
    { databaseId: 5, status: "completed", conclusion: "success", url: "u5", createdAt: "2026-11-29T05:00:00Z", headSha: SHA, headBranch: "main", event: "push" },
  ];
  const ok = readMacosRuns(() => ({ status: 0, stdout: JSON.stringify(list), stderr: "" }), SHA);
  assert.deepEqual(ok.runs.map((r) => r.id), [2, 1]);
  assert.match(readMacosRuns(() => ({ status: 1, stdout: "", stderr: "HTTP 502" }), SHA).error, /HTTP 502/);
  assert.match(readMacosRuns(() => ({ status: 0, stdout: "{}", stderr: "" }), SHA).error, /unreadable answer/);
});

test("macosVerdict and planMacosRun: reuse passed or running, dispatch otherwise, recheck only replaces a passed run", () => {
  const r = (status, conclusion = null, id = 1) => ({ id, status, conclusion, url: `u${id}` });
  assert.equal(macosVerdict([]), "missing");
  assert.equal(macosVerdict([r("completed", "failure")]), "failed");
  assert.equal(macosVerdict([r("completed", "cancelled")]), "failed");
  assert.equal(macosVerdict([r("in_progress", null, 2), r("completed", "failure")]), "running");
  assert.equal(macosVerdict([r("completed", "failure", 2), r("completed", "success", 1)]), "success");
  assert.equal(planMacosRun([r("completed", "success", 5)], false).action, "reuse");
  assert.equal(planMacosRun([r("completed", "success", 5)], false).run.id, 5);
  assert.equal(planMacosRun([r("queued", null, 6)], false).run.id, 6);
  assert.equal(planMacosRun([r("completed", "failure")], false).action, "dispatch");
  assert.equal(planMacosRun([], false).action, "dispatch");
  assert.equal(planMacosRun([r("completed", "success")], true).action, "dispatch");
  // A run that is still going is never doubled, not even with --recheck.
  assert.equal(planMacosRun([r("in_progress", null, 6)], true).action, "reuse");
  const text = describeMacosPlan(planMacosRun([], false), [], false);
  assert.match(text, /^missing\..*gh workflow run native-macos\.yml/);
});

test("runRelease reuses a green macOS run for HEAD and does not dispatch another", async () => {
  const { io, events, logs, macosDispatched } = fakeIo();
  await runRelease([V], io);
  assert.equal(macosDispatches(events), 0);
  assert.deepEqual(macosDispatched, []);
  assert.ok(logs.some((l) => /macOS check \(native-macos\.yml\) already passed for aaaaaaaaaaaa, reusing it: https:\/\/example\.test\/macos\/7000/.test(l)));
  assert.ok(logs.some((l) => /macOS: native-macos\.yml passed for aaaaaaaaaaaa/.test(l)));
  // The wait comes after packaging and before the tag.
  const wait = events.findIndex((e) => e.startsWith("capture gh run view 7000") && e.includes("status,conclusion"));
  assert.ok(wait > indexOf(events, "visible " + process.execPath) && wait < indexOf(events, "visible git tag"));
});

test("runRelease dispatches the macOS run on main when there is none, right after the early run and before the build", async () => {
  const { io, events, logs, macosDispatched } = fakeIo({ macos: { runs: [] } });
  await runRelease([V], io);
  assert.equal(macosDispatches(events), 1);
  assert.deepEqual(macosDispatched, [7000]);
  const early = indexOf(events, "capture gh workflow run native-release-monoptah.yml");
  const mac = events.indexOf(`capture ${MACOS_DISPATCH}`);
  assert.ok(early < mac && mac < indexOf(events, "visible cargo build"));
  assert.ok(logs.some((l) => /no run for this commit, starting one/.test(l)));
  assert.ok(logs.some((l) => /macOS check run .*https:\/\/example\.test\/macos\/7000/.test(l)));
  assert.ok(logs.some((l) => /macOS: native-macos\.yml passed/.test(l)));
});

test("runRelease dispatches a new macOS run when the last one failed or was cancelled", async () => {
  for (const last of [failedRun, { status: "completed", conclusion: "cancelled" }]) {
    const { io, events, logs } = fakeIo({ macos: { runs: [last] } });
    await runRelease([V], io);
    assert.equal(macosDispatches(events), 1, last.conclusion);
    assert.ok(logs.some((l) => /the last run did not pass, starting a new one/.test(l)));
  }
});

test("runRelease reuses a macOS run that is queued or in progress and waits for it", async () => {
  const states = [{ status: "queued", conclusion: null }, { status: "in_progress", conclusion: null }, green];
  const { io, events, logs } = fakeIo({
    macos: { runs: [{ status: "in_progress", conclusion: null }], view: (id, n) => states[Math.min(n - 1, states.length - 1)] },
  });
  await runRelease([V], io);
  assert.equal(macosDispatches(events), 0);
  assert.ok(logs.some((l) => /is already running for aaaaaaaaaaaa, reusing it/.test(l)));
  assert.ok(logs.some((l) => /macOS: waiting for native-macos\.yml, 0 min elapsed: https:\/\/example\.test\/macos\/7000 \(queued\)/.test(l)));
  assert.ok(events.filter((e) => e === "sleep").length >= 2);
});

test("--recheck dispatches a fresh macOS run even when one passed, but never doubles a running one", async () => {
  const forced = fakeIo({ macos: { runs: [green] } });
  await runRelease([V, "--recheck"], forced.io);
  assert.equal(macosDispatches(forced.events), 1);
  assert.ok(forced.logs.some((l) => /--recheck, starting a fresh run/.test(l)));
  // The wait is on the fresh run (7001), not on the old green one.
  assert.ok(forced.events.some((e) => e.startsWith("capture gh run view 7001")));
  assert.ok(!forced.events.some((e) => e.startsWith("capture gh run view 7000")));
  const running = fakeIo({ macos: { runs: [{ status: "in_progress", conclusion: null }], view: () => green } });
  await runRelease([V, "--recheck"], running.io);
  assert.equal(macosDispatches(running.events), 0);
});

test("a failed macOS run stops before the tag, names the run and is left alone", async () => {
  const { io, events } = fakeIo({ macos: { runs: [{ status: "in_progress", conclusion: null }], view: () => failedRun } });
  const err = await runRelease([V], io).catch((e) => e);
  assert.match(err.message, /native-macos\.yml did not succeed for commit aaaaaaaaaaaa: https:\/\/example\.test\/macos\/7000 \(failure\)\. Nothing was tagged\. Fix the cause on main.*run this script again/s);
  assert.ok(!visible(events).some((c) => /^(git tag|git push|gh )/.test(c)));
  // Only the early release run is cancelled; the macOS run is never touched.
  assert.ok(cmds(events).includes("gh run cancel 4242 --repo hhoangg/zptah"));
  assert.deepEqual(macosCancels(events), []);
  assert.match(err.message, /early CI run .* was cancelled/);
});

test("a cancelled macOS run counts as a failure", async () => {
  const { io, events } = fakeIo({ macos: { runs: [{ status: "in_progress", conclusion: null }], view: () => ({ status: "completed", conclusion: "cancelled" }) } });
  await assert.rejects(runRelease([V], io), /did not succeed.*\(cancelled\)\. Nothing was tagged/s);
  assert.ok(!visible(events).some((c) => /^(git tag|git push|gh )/.test(c)));
});

test("a macOS run that does not finish in time stops before the tag and is not cancelled", async () => {
  const { io, events } = fakeIo({ macos: { runs: [{ status: "in_progress", conclusion: null }], view: () => ({ status: "in_progress", conclusion: null }) } });
  const err = await runRelease([V, "--macos-timeout", "2"], io).catch((e) => e);
  assert.match(err.message, /native-macos\.yml for commit aaaaaaaaaaaa did not finish within 2 minutes.*Nothing was tagged.*not cancelled.*--macos-timeout/s);
  assert.ok(!visible(events).some((c) => /^(git tag|git push|gh )/.test(c)));
  assert.equal(events.filter((e) => e === "sleep").length, 4); // 2 min at 30 s
  assert.deepEqual(macosCancels(events), []);
  assert.ok(cmds(events).includes("gh run cancel 4242 --repo hhoangg/zptah"));
});

test("a macOS run that stays queued is reported once, then waited for until the timeout", async () => {
  const { io, logs } = fakeIo({ macos: { runs: [{ status: "queued", conclusion: null }], view: () => ({ status: "queued", conclusion: null }) } });
  await assert.rejects(runRelease([V, "--macos-timeout", "15"], io), /did not finish within 15 minutes/);
  assert.equal(logs.filter((l) => /has been queued for .* minutes\. GitHub allows 5 concurrent macOS jobs/.test(l)).length, 1);
});

test("a macOS run stuck with no job is cancelled, confirmed and replaced, at most MAX_REDISPATCH times", async () => {
  const stuck = { runs: [{ status: "queued", conclusion: null }], view: (id) => ({ status: id >= 7002 ? "completed" : "queued", conclusion: id >= 7002 ? "success" : null }) };
  const once = fakeIo({ macos: { runs: stuck.runs, view: (id) => ({ status: id >= 7001 ? "completed" : "queued", conclusion: id >= 7001 ? "success" : null }) }, early: { jobs: (id) => (id === 7000 ? 0 : 3) } });
  await runRelease([V], once.io);
  assert.ok(once.events.includes("capture gh run cancel 7000 --repo hhoangg/zptah"));
  assert.equal(macosDispatches(once.events), 1);
  assert.ok(once.logs.some((l) => /queued with no job for 10 minutes.*Cancelling it/s.test(l) || /stuck queue/.test(l)));
  assert.ok(once.logs.some((l) => /New macOS run 1 of 2: https:\/\/example\.test\/macos\/7001/.test(l)));
  // Every new run is stuck too: after MAX_REDISPATCH replacements the script stops.
  const always = fakeIo({ macos: { runs: stuck.runs, view: () => ({ status: "queued", conclusion: null }) }, early: { jobs: (id) => (id >= 7000 ? 0 : 3) } });
  await assert.rejects(runRelease([V, "--macos-timeout", "120"], always.io), /2 new macOS runs were already stuck too\. Nothing was tagged/);
  assert.equal(macosDispatches(always.events), 2);
  // An unconfirmed cancel never dispatches a second run.
  const noCancel = fakeIo({ macos: { runs: stuck.runs, view: () => ({ status: "queued", conclusion: null }) }, early: { jobs: (id) => (id === 7000 ? 0 : 3), cancelFails: true } });
  await assert.rejects(runRelease([V, "--macos-timeout", "120"], noCancel.io), /cancel could not be confirmed.*two runs must not race.*Nothing was tagged/s);
  assert.equal(macosDispatches(noCancel.events), 0);
});

test("the macOS dispatch is refused when origin/main is not the release commit, when gh refuses and when the run is lost", async () => {
  const moved = fakeIo({ macos: { runs: [], remoteMain: "e".repeat(40) } });
  await assert.rejects(runRelease([V], moved.io), /origin\/main is eeeeeeeeeeee, not the release commit aaaaaaaaaaaa.*Nothing was tagged/s);
  assert.equal(macosDispatches(moved.events), 0);
  assert.ok(cmds(moved.events).includes("gh run cancel 4242 --repo hhoangg/zptah"));
  assert.ok(!visible(moved.events).some((c) => c.startsWith("cargo")));
  const refused = fakeIo({ macos: { runs: [], dispatchFails: true } });
  await assert.rejects(runRelease([V], refused.io), /Could not dispatch native-macos\.yml: HTTP 403.*Start it by hand: gh workflow run native-macos\.yml/s);
  assert.ok(!visible(refused.events).some((c) => c.startsWith("cargo")));
  const lost = fakeIo({ macos: { runs: [], hidden: true } });
  await assert.rejects(runRelease([V], lost.io), /was dispatched but its run was not found.*reuses it/s);
  assert.equal(macosDispatches(lost.events), 1);
});

test("a macOS run list that cannot be read stops the release before anything is built", async () => {
  const { io, events } = fakeIo();
  const capture = io.capture;
  io.capture = (c, a) => (c === "gh" && a.includes("native-macos.yml") && a[0] === "run" ? { status: 1, stdout: "", stderr: "HTTP 502" } : capture(c, a));
  await assert.rejects(runRelease([V], io), /Could not read the native-macos\.yml runs: HTTP 502\. Nothing was started or tagged/);
  assert.ok(!visible(events).some((c) => c.startsWith("cargo")));
});

test("a failed wait for a flaky read is tolerated, five in a row stop the release", async () => {
  let reads = 0;
  const flaky = fakeIo({ macos: { runs: [{ status: "in_progress", conclusion: null }], view: () => green } });
  const capture = flaky.io.capture;
  flaky.io.capture = (c, a) => (c === "gh" && a[1] === "view" && a[2] === "7000" && ++reads <= 2 ? { status: 1, stdout: "", stderr: "HTTP 502" } : capture(c, a));
  await runRelease([V], flaky.io);
  assert.ok(flaky.logs.some((l) => /macOS: could not read the runs \(could not read/.test(l)));
  const broken = fakeIo({ macos: { runs: [{ status: "in_progress", conclusion: null }] } });
  const bcap = broken.io.capture;
  broken.io.capture = (c, a) => (c === "gh" && a[1] === "view" && a[2] === "7000" ? { status: 1, stdout: "", stderr: "HTTP 502" } : bcap(c, a));
  await assert.rejects(runRelease([V], broken.io), /five times in a row.*Nothing was tagged/s);
});

test("--dry-run never dispatches a macOS run and reports its state", async () => {
  const cases = [
    [[], /missing\..*A real run would dispatch it: gh workflow run native-macos\.yml --repo hhoangg\/zptah --ref main/],
    [[green], /passed\. Last run: run 7000 \(success\).*A real run reuses https:\/\/example\.test\/macos\/7000/],
    [[{ status: "in_progress", conclusion: null }], /running\..*A real run reuses/],
    [[failedRun], /failed\. Last run: run 7000 \(failure\).*A real run would dispatch it/],
  ];
  for (const [runs, expected] of cases) {
    const { io, events, logs, macosDispatched } = fakeIo({ macos: { runs } });
    await runRelease([V, "--dry-run"], io);
    assert.equal(macosDispatches(events), 0);
    assert.deepEqual(macosDispatched, []);
    assert.ok(!events.some((e) => e.startsWith("capture gh workflow")));
    assert.ok(logs.some((l) => /macOS check \(native-macos\.yml\) for aaaaaaaaaaaa: /.test(l) && expected.test(l)), String(expected));
    assert.ok(!events.some((e) => e.startsWith("capture gh run view 70") && e.includes("status,conclusion")), "a dry run does not wait");
  }
  const recheck = fakeIo({ macos: { runs: [green] } });
  await runRelease([V, "--dry-run", "--recheck"], recheck.io);
  assert.ok(recheck.logs.some((l) => /would dispatch it again \(--recheck\)/.test(l)));
  assert.equal(macosDispatches(recheck.events), 0);
});

test("the native:check stamp is gone from the script", () => {
  const script = read("scripts/native-release-macos-local.mjs");
  assert.ok(!/\bstamp\b|writeStamp|STAMP_FILE/i.test(script));
  assert.ok(!script.includes("native-check-stamp"));
  assert.ok(!/rustcVersion/.test(script));
});

test("native-macos.yml starts only by dispatch or nightly schedule, never from a PR, with timeouts and only the sccache secrets", () => {
  const text = read(`.github/workflows/${MACOS_WORKFLOW_FILE}`);
  const code = text.replace(/^\s*#.*$/gm, "");
  const onBlock = /^on:\n((?:  .*\n|\n)+?)(?=\S)/m.exec(code)[1];
  const triggers = [...onBlock.matchAll(/^  ([a-z_]+):/gm)].map((m) => m[1]).sort();
  assert.deepEqual(triggers, ["schedule", "workflow_dispatch"]);
  assert.match(onBlock, /cron: "0 19 \* \* \*"/);
  assert.ok(!/pull_request|workflow_run|\bpush:|labeled|paths:/.test(onBlock));
  assert.match(code, /^permissions:\n  contents: read\n/m);
  // Only the gate job gets actions: read.
  assert.equal((code.match(/actions: read/g) ?? []).length, 1);
  assert.match(code, /\n  gate:\n[\s\S]*?permissions:\n      actions: read\n      contents: read\n/);
  const secrets = [...new Set([...code.matchAll(/secrets\.([A-Z_0-9]+)/g)].map((m) => m[1]))].sort();
  assert.deepEqual(secrets, ["SCCACHE_R2_ACCESS_KEY_ID", "SCCACHE_R2_BUCKET", "SCCACHE_R2_ENDPOINT", "SCCACHE_R2_SECRET_ACCESS_KEY"]);
  assert.match(code, /^concurrency:\n  group: native-macos-\$\{\{ github\.sha \}\}\n  cancel-in-progress: false/m);
  const jobs = [...code.slice(code.indexOf("\njobs:\n")).matchAll(/^  ([a-z][a-z0-9-]*):\s*$/gm)].map((m) => m[1]);
  assert.deepEqual(jobs, ["gate", "macos"]);
  // Gate: cheap Linux job; the macOS job needs it and the job name is the one the release script reads.
  assert.match(code, /\n  gate:\n    name: Gate\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n/);
  assert.match(code, /\n    needs: gate\n    if: needs\.gate\.outputs\.run == 'true'\n/);
  assert.ok(code.includes(`name: ${MACOS_JOB_NAME}\n    needs: gate`));
  assert.match(code, /\n    runs-on: macos-latest\n/);
  assert.ok(!/-(large|xlarge)/.test(code));
  assert.match(code, /\n    timeout-minutes: 120\n/);
  assert.ok(code.includes("run: npm run native:check"));
  assert.ok(code.includes("npm ci"));
  // sccache: pinned action, dependencies only, no secret echo, no tracing.
  assert.match(code, /mozilla-actions\/sccache-action@v\d+\.\d+\.\d+/);
  assert.ok(code.includes("RUSTC_WRAPPER=$GITHUB_WORKSPACE/scripts/ci/sccache-deps-only.sh"));
  assert.ok(!/set -x|SCCACHE_LOG/.test(code));
  assert.ok(code.includes("SCCACHE_S3_KEY_PREFIX: macos-arm64/native-dev"));
  assert.ok(code.includes("SCCACHE_S3_RW_MODE: READ_WRITE") && !code.includes("READ_ONLY"));
  assert.ok(code.includes("SCCACHE_IGNORE_SERVER_IO_ERROR=1") && code.includes("SCCACHE_IDLE_TIMEOUT"));
  assert.ok(code.includes('::add-mask::$SCCACHE_ENDPOINT') && code.includes('::add-mask::$host') && code.includes('::add-mask::$SCCACHE_BUCKET'));
  // The credentials live in the env of two steps only (start and size report), never in GITHUB_ENV,
  // and the start step wires them on main only.
  const env = code.slice(code.indexOf("echo \"enabled=true\""));
  assert.ok(!/AWS_|SECRET|SCCACHE_BUCKET|SCCACHE_ENDPOINT/.test(env.slice(0, env.indexOf("GITHUB_ENV") + 10)), "no credential is written to GITHUB_ENV");
  const stepsWithSecrets = code.split(/\n      - /).filter((step) => /secrets\./.test(step));
  assert.deepEqual(stepsWithSecrets.map((step) => /name: (.*)/.exec(step)[1]), ["Start sccache", "R2 cache size"]);
  assert.ok(/AWS_ACCESS_KEY_ID: \$\{\{ github\.ref == 'refs\/heads\/main' && secrets\./.test(code));
  assert.ok(!/GITHUB_ENV[\s\S]*AWS_/.test(code.slice(code.indexOf("Start sccache"), code.indexOf("name: Disk before"))));
  assert.match(code, /rust_cache:\n        description: .*\n        type: boolean\n        default: true/);
  assert.ok(code.includes("if: github.event_name != 'workflow_dispatch' || inputs.rust_cache"));
  assert.ok(code.includes('CARGO_INCREMENTAL: "0"'));
  // The same nextest version as native.yml.
  const nextest = /tool: (nextest@[\d.]+)/.exec(read(".github/workflows/native.yml"))[1];
  assert.ok(code.includes(`tool: ${nextest}`));
  // native.yml and the release workflow keep to Linux and Windows.
  for (const file of ["native.yml", "native-release-monoptah.yml"])
    assert.ok(!/runs-on:.*macos|os: .*macos|- os: macos/.test(read(`.github/workflows/${file}`)), file);
  assert.ok(macosDispatchArgs().includes("native-macos.yml"));
});

// Shell scripts that run only on the macOS and Linux runners; Windows has no sh to run them.
test("the sccache wrapper sends only dependencies outside the checkout through sccache", { skip: process.platform === "win32" }, () => {
  const wrapper = join(root, "scripts/ci/sccache-deps-only.sh");
  const dir = mkdtempSync(join(tmpdir(), "wrapper-"));
  writeFileSync(join(dir, "sccache"), "#!/bin/sh\necho \"sccache $*\"\n", { mode: 0o755 });
  const base = { PATH: `${dir}:/usr/bin:/bin` };
  const run = (env, args = ["echo", "direct"]) => spawnSync(wrapper, args, { encoding: "utf8", env: { ...base, ...env } }).stdout.trim();
  assert.equal(run({}, ["rustc", "-vV"]), "sccache rustc -vV");
  assert.equal(run({ CARGO_PRIMARY_PACKAGE: "1" }), "direct");
  // Workspace and path crates are compiled directly; a sibling directory with the same prefix is not.
  const ws = { GITHUB_WORKSPACE: "/x/repo/" };
  assert.equal(run({ ...ws, CARGO_MANIFEST_DIR: "/x/repo/crates/monocode-core" }), "direct");
  assert.equal(run({ ...ws, CARGO_MANIFEST_DIR: "/x/repo/vendor/gpui-pre" }), "direct");
  assert.equal(run({ ...ws, CARGO_MANIFEST_DIR: "/x/repo" }), "direct");
  assert.equal(run({ ...ws, CARGO_MANIFEST_DIR: "/x/repo2/crates/a" }, ["rustc"]), "sccache rustc");
  assert.equal(run({ GITHUB_WORKSPACE: "/x/repo", CARGO_MANIFEST_DIR: "/Users/r/.cargo/registry/src/serde-1" }, ["rustc"]), "sccache rustc");
  // Without GITHUB_WORKSPACE only the primary rule applies.
  assert.equal(run({ CARGO_MANIFEST_DIR: "/x/repo/crates/a" }, ["rustc"]), "sccache rustc");
  // No sccache binary: the compiler runs directly.
  const none = spawnSync(wrapper, ["echo", "direct"], { encoding: "utf8", env: { PATH: "/usr/bin:/bin" } });
  assert.equal(none.stdout.trim(), "direct");
  assert.ok(statSync(wrapper).mode & 0o111, "executable");
});

test("--recheck reuses a run that is in progress even when an older run passed, and dispatches nothing", async () => {
  const r = (status, conclusion, id) => ({ id, status, conclusion, url: `u${id}` });
  const plan = planMacosRun([r("in_progress", null, 2), r("completed", "success", 1)], true);
  assert.deepEqual([plan.action, plan.verdict, plan.run.id], ["reuse", "running", 2]);
  // Without --recheck the passed run wins.
  assert.equal(planMacosRun([r("in_progress", null, 2), r("completed", "success", 1)], false).run.id, 1);
  const { io, events } = fakeIo({ macos: { runs: [green, { status: "in_progress", conclusion: null }], view: () => green } });
  await runRelease([V, "--recheck"], io);
  assert.equal(macosDispatches(events), 0);
  assert.ok(events.some((e) => e.startsWith("capture gh run view 7001")));
});

test("the macOS dispatch needs a successful read of the existing runs first, and never picks an older run", async () => {
  const listCalls = (fake, okCalls) => {
    let n = 0;
    const capture = fake.io.capture;
    fake.io.capture = (c, a) => (c === "gh" && a[0] === "run" && a[1] === "list" && a.includes("native-macos.yml") && ++n > okCalls ? { status: 1, stdout: "", stderr: "HTTP 502" } : capture(c, a));
  };
  // The first read (plan) works, every later one fails: nothing is dispatched.
  const broken = fakeIo({ macos: { runs: [failedRun] } });
  listCalls(broken, 1);
  await assert.rejects(runRelease([V], broken.io), /Could not read the native-macos\.yml runs before dispatching: HTTP 502\. Nothing was dispatched or tagged/);
  assert.equal(macosDispatches(broken.events), 0);
  assert.ok(!visible(broken.events).some((c) => c.startsWith("cargo")));
  // One failed read is retried.
  const flaky = fakeIo({ macos: { runs: [failedRun] } });
  let n = 0;
  const capture = flaky.io.capture;
  flaky.io.capture = (c, a) => (c === "gh" && a[0] === "run" && a[1] === "list" && a.includes("native-macos.yml") && ++n === 2 ? { status: 1, stdout: "", stderr: "HTTP 502" } : capture(c, a));
  await runRelease([V], flaky.io);
  assert.equal(macosDispatches(flaky.events), 1);
  // The wait is on the new run (7001), not on the old failed one.
  assert.ok(flaky.events.some((e) => e.startsWith("capture gh run view 7001")));
  assert.ok(!flaky.events.some((e) => e.startsWith("capture gh run view 7000")));
});

test("the stuck-queue clock of a reused macOS run starts at its creation, not when the wait starts", async () => {
  const run15 = { status: "queued", conclusion: null, ageMs: 15 * MIN };
  const { io, events, logs } = fakeIo({
    macos: { runs: [run15], view: (id) => ({ status: id >= 7001 ? "completed" : "queued", conclusion: id >= 7001 ? "success" : null }) },
    early: { jobs: (id) => (id === 7000 ? 0 : 3) },
  });
  await runRelease([V], io);
  const cancel = events.indexOf("capture gh run cancel 7000 --repo hhoangg/zptah");
  assert.ok(cancel >= 0, "cancelled at once");
  assert.equal(events.slice(0, cancel).filter((e) => e === "sleep").length, 0);
  assert.equal(macosDispatches(events), 1);
  assert.ok(logs.some((l) => /queued with no job for 15 minutes/.test(l)));
  // A young run is not touched.
  const young = fakeIo({ macos: { runs: [{ status: "queued", conclusion: null, ageMs: 1 * MIN }], view: () => green }, early: { jobs: (id) => (id === 7000 ? 0 : 3) } });
  await runRelease([V], young.io);
  assert.deepEqual(macosCancels(young.events), []);
});

test("the early run limit warning does not fire with the default timeouts", async () => {
  const { io, logs } = fakeIo();
  await runRelease([V], io);
  assert.ok(!logs.some((l) => /Warning: the early run waits/.test(l)));
});

// ---- --local-check ------------------------------------------------------------
const macosGhCalls = (events) => events.filter((e) => /^capture gh (run list .*native-macos\.yml|workflow run native-macos\.yml|run view 70\d\d)/.test(e));

test("--local-check parses, and cannot be combined with --recheck or --macos-timeout", () => {
  assert.equal(parseArgs([V]).localCheck, false);
  assert.equal(parseArgs([V, "--local-check"]).localCheck, true);
  assert.equal(parseArgs(["--local-check", V, "--dry-run"]).localCheck, true);
  assert.throws(() => parseArgs([V, "--local-check", "--recheck"]), /--local-check.*cannot be combined with --recheck/);
  assert.throws(() => parseArgs([V, "--recheck", "--local-check"]), /cannot be combined with --recheck/);
  assert.throws(() => parseArgs([V, "--local-check", "--macos-timeout", "30"]), /cannot be combined with --macos-timeout/);
  assert.throws(() => parseArgs([V, "--macos-timeout=30", "--local-check"]), /cannot be combined with --macos-timeout/);
  // --ci-timeout still applies: native.yml is still waited for.
  assert.equal(parseArgs([V, "--local-check", "--ci-timeout", "5"]).ciTimeoutMinutes, 5);
  assert.match(USAGE, /\[--local-check\]/);
});

test("--local-check runs native:check on this Mac instead of the macOS CI run, warns and says so in the notes", async () => {
  const { io, events, logs, texts } = fakeIo({ macos: { runs: [] } });
  await runRelease([V, "--local-check"], io);
  assert.equal(logs[0], LOCAL_CHECK_WARNING);
  assert.match(LOCAL_CHECK_WARNING, /SKIPPED.*GitHub cannot provide a macOS runner/s);
  assert.deepEqual(macosGhCalls(events), []);
  assert.ok(!events.some((e) => e.startsWith("capture git ls-remote origin refs/heads/main")));
  const check = indexOf(events, "visible npm run native:check");
  assert.ok(check > indexOf(events, "capture gh workflow run native-release-monoptah.yml") && check < indexOf(events, "visible cargo build"));
  assert.match(texts[NOTES_OUT], new RegExp(`\n\n${LOCAL_CHECK_NOTE.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\n$`));
  assert.ok(logs.some((l) => l.includes("Release notes") && l.includes(LOCAL_CHECK_NOTE)));
  assert.ok(!logs.some((l) => /Waiting for native-macos\.yml/.test(l)));
  // native.yml is still required.
  assert.ok(events.some((e) => e.includes(`gh api ${ciRunsPath(SHA)}`)));
  // Without the flag the line is not in the notes.
  const plain = fakeIo();
  await runRelease([V], plain.io);
  assert.ok(!plain.texts[NOTES_OUT].includes(LOCAL_CHECK_NOTE));
});

test("a failing local native:check stops before the build and the tag and cancels the early run", async () => {
  const { io, events } = fakeIo({ failOn: "npm run native:check" });
  const err = await runRelease([V, "--local-check"], io).catch((e) => e);
  assert.match(err.message, /native:check failed.*early CI run .* was cancelled/s);
  assert.ok(!visible(events).some((c) => /^(cargo|git tag|git push|gh )/.test(c)));
  assert.deepEqual(macosGhCalls(events), []);
});

test("--local-check --dry-run runs native:check, shows the notes line and never touches the macOS run", async () => {
  const { io, events, logs } = fakeIo();
  await runRelease([V, "--local-check", "--dry-run"], io);
  assert.ok(visible(events).some((c) => c === "npm run native:check"));
  assert.deepEqual(macosGhCalls(events), []);
  assert.ok(logs.some((l) => l.includes("Release notes") && l.includes(LOCAL_CHECK_NOTE)));
  assert.ok(logs.some((l) => /npm run native:check ran on this Mac \(--local-check\)/.test(l)));
});

// ---- nightly runs and the macOS job ------------------------------------------------
const skippedJobs = [{ name: "Gate", status: "completed", conclusion: "success" }, { name: "macOS check", status: "completed", conclusion: "skipped" }];

test("a nightly (schedule) run on main whose macOS job succeeded is reused like a dispatched one", async () => {
  const { io, events, logs } = fakeIo({ macos: { runs: [{ ...green, event: "schedule" }] } });
  await runRelease([V], io);
  assert.equal(macosDispatches(events), 0);
  assert.ok(logs.some((l) => /already passed for aaaaaaaaaaaa, reusing it/.test(l)));
  assert.ok(events.some((e) => e.startsWith("capture gh run view 7000 --repo hhoangg/zptah --json jobs")));
});

test("a success run whose macOS job was skipped is not accepted: a new run is dispatched and waited for", async () => {
  const { io, events, logs } = fakeIo({ macos: { runs: [{ ...green, event: "schedule", jobs: skippedJobs }] } });
  await runRelease([V], io);
  assert.equal(macosDispatches(events), 1);
  assert.ok(logs.some((l) => /the last run did not pass, starting a new one/.test(l)));
  assert.ok(events.some((e) => e.startsWith("capture gh run view 7001") && e.includes("status,conclusion")));
  // A skipped run next to a real success: the real one is reused.
  const both = fakeIo({ macos: { runs: [green, { ...green, event: "schedule", jobs: skippedJobs }] }, });
  await runRelease([V], both.io);
  assert.equal(macosDispatches(both.events), 0);
  // The dry run reports it as not passed.
  const dry = fakeIo({ macos: { runs: [{ ...green, event: "schedule", jobs: skippedJobs }] } });
  await runRelease([V, "--dry-run"], dry.io);
  assert.ok(dry.logs.some((l) => /macOS check \(native-macos\.yml\) for aaaaaaaaaaaa: failed\. Last run: run 7000 \(skipped\).*would dispatch/.test(l)));
  assert.equal(macosDispatches(dry.events), 0);
});

test("only runs on main from a dispatch or the schedule count", () => {
  const rows = [
    { databaseId: 1, status: "completed", conclusion: "success", url: "u", createdAt: "x", headSha: SHA, headBranch: "feature", event: "schedule" },
    { databaseId: 2, status: "completed", conclusion: "success", url: "u", createdAt: "x", headSha: SHA, headBranch: "main", event: "pull_request" },
  ];
  assert.deepEqual(readMacosRuns(() => ({ status: 0, stdout: JSON.stringify(rows), stderr: "" }), SHA).runs, []);
});

test("job read failures: retried, then the release stops before the build and the tag", async () => {
  const flaky = fakeIo({ macos: { jobs: (id, n) => (n <= 2 ? null : [{ name: "macOS check", conclusion: "success" }]) } });
  await runRelease([V], flaky.io);
  assert.equal(macosDispatches(flaky.events), 0);
  const broken = fakeIo({ macos: { jobs: () => null } });
  await assert.rejects(runRelease([V], broken.io), /Could not read the jobs of native-macos\.yml run https:\/\/example\.test\/macos\/7000: HTTP 502\. Nothing was tagged/);
  assert.ok(!visible(broken.events).some((c) => c.startsWith("cargo")));
  assert.equal(macosDispatches(broken.events), 0);
  // The dry run reports the problem instead of failing.
  const dry = fakeIo({ macos: { jobs: () => null } });
  await runRelease([V, "--dry-run"], dry.io);
  assert.ok(dry.logs.some((l) => /for aaaaaaaaaaaa: unknown \(Could not read the jobs/.test(l)));
});

test("a reused run that finishes with its macOS job skipped does not pass the wait", async () => {
  const { io, events } = fakeIo({
    macos: { runs: [{ status: "in_progress", conclusion: null }], view: () => green, jobs: () => skippedJobs },
  });
  await assert.rejects(runRelease([V], io), /did not succeed.*"macOS check" job skipped\. Nothing was tagged/s);
  assert.ok(!visible(events).some((c) => /^(git tag|git push|gh )/.test(c)));
});

// ---- the nightly gate job, run against a fake gh -----------------------------------------
test("the gate job: dispatch always runs, the nightly run skips off main and when the macOS job already passed", { skip: process.platform === "win32" }, () => {
  const text = read(`.github/workflows/${MACOS_WORKFLOW_FILE}`);
  const match = /- id: decide\n(?:        .*\n)*?        run: \|\n((?:          .*\n|\n)+)/.exec(text);
  assert.ok(match, "the decide step");
  const script = match[1].replace(/^ {10}/gm, "");
  const dir = mkdtempSync(join(tmpdir(), "gate-"));
  writeFileSync(
    join(dir, "gh"),
    `#!/bin/sh
case "$2" in
  *"/runs?head_sha="*) [ -n "$FAKE_FAIL" ] && exit 1; for id in $FAKE_IDS; do echo "$id"; done ;;
  */jobs) id="\${2#*/runs/}"; id="\${id%%/*}"; case " $FAKE_PASS " in *" $id "*) echo 1 ;; *) echo 0 ;; esac ;;
esac
`,
    { mode: 0o755 },
  );
  const gate = (extra) => {
    const out = join(dir, "out");
    writeFileSync(out, "");
    const result = spawnSync("bash", ["-c", script], {
      encoding: "utf8",
      env: { PATH: `${dir}:/usr/bin:/bin`, GH_TOKEN: "x", EVENT: "schedule", REF: "refs/heads/main", SHA, REPO: "o/r", RUN_ID: "99", GITHUB_OUTPUT: out, ...extra },
    });
    assert.equal(result.status, 0, result.stderr);
    return readFileSync(out, "utf8").trim();
  };
  assert.equal(gate({ EVENT: "workflow_dispatch", REF: "refs/heads/x", FAKE_IDS: "1", FAKE_PASS: "1" }), "run=true");
  assert.equal(gate({ FAKE_IDS: "" }), "run=true");
  assert.equal(gate({ REF: "refs/heads/feature" }), "run=false");
  assert.equal(gate({ FAKE_IDS: "5 6", FAKE_PASS: "6" }), "run=false");
  // A success whose macOS job was skipped does not count, nor does this very run.
  assert.equal(gate({ FAKE_IDS: "5 99", FAKE_PASS: "99" }), "run=true");
  assert.equal(gate({ FAKE_IDS: "5", FAKE_PASS: "" }), "run=true");
  // A read error fails open.
  assert.equal(gate({ FAKE_FAIL: "1" }), "run=true");
});

test("among unfinished macOS runs a running one wins, then the oldest queued one", async () => {
  const r = (status, id) => ({ id, status, conclusion: null, url: `u${id}` });
  // Newest first, as read: a nightly run (3) queued behind a dispatch (2, running) and an older queued one (1).
  assert.equal(planMacosRun([r("queued", 3), r("in_progress", 2), r("queued", 1)], false).run.id, 2);
  assert.equal(planMacosRun([r("queued", 3), r("pending", 2), r("queued", 1)], false).run.id, 1);
  assert.equal(planMacosRun([r("queued", 3), r("queued", 2)], true).run.id, 2);
});

test("a waited-for run that ends with its macOS job skipped is replaced by another run that passed, else it fails", async () => {
  const jobsOf = (byId) => (id) => byId[id] ?? [{ name: "macOS check", conclusion: "success" }];
  // The awaited run 7001 (a nightly run) is skipped; run 7000 passed its job.
  const ok = fakeIo({
    macos: { runs: [{ ...green, event: "schedule" }, { status: "in_progress", conclusion: null }], jobs: jobsOf({ 7001: skippedJobs }), view: () => green },
  });
  // Plan: 7001 is in progress and is reused over the passed 7000 only with --recheck; use it.
  await runRelease([V, "--recheck"], ok.io);
  assert.equal(macosDispatches(ok.events), 0);
  assert.ok(ok.logs.some((l) => /macOS: native-macos\.yml passed.*example\.test\/macos\/7000.*"macOS check" job skipped/.test(l)));
  // No other run passed: the release stops.
  const bad = fakeIo({ macos: { runs: [{ status: "in_progress", conclusion: null }], jobs: () => skippedJobs, view: () => green } });
  await assert.rejects(runRelease([V], bad.io), /did not succeed.*"macOS check" job skipped/s);
});
