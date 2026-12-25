// Runs the iPhone app's link core (ios/core) against a real relay and a real desktop, all local and thrown away:
//   - the Worker under `wrangler dev --local` (web/e2e/lib/server.ts) with an account made by a software passkey;
//   - `web_link_headless`, the scripted desktop of the web E2E harness;
//   - the zptah app itself, without a display (ZED_HEADLESS), with fake-claude.mjs as its agent.
// Start it with ios/scripts/test-live.sh. Everything is created in one temp dir and only localhost is contacted.
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createConnection, createServer } from "node:net";
import { createInterface } from "node:readline";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { anonymise } from "./anonymise.mjs";
import { pageCases, VAULT_VALUES } from "./pages.mjs";

const repo = resolve(fileURLToPath(import.meta.url), "../../../..");
const target = join(repo, "crates/monocode-gpui/target/native-dev");
const bin = {
  client: process.env.LIVE_CLIENT_BIN ?? join(repo, "ios/core/target/debug/examples/live_client"),
  headless: process.env.LIVE_HEADLESS_BIN ?? join(target, "web_link_headless"),
  app: process.env.LIVE_APP_BIN ?? join(target, "monocode-gpui"),
};
for (const [name, path] of Object.entries(bin)) if (!existsSync(path)) throw new Error(`${name} is not built: ${path}`);
const fixtures = process.argv.includes("--fixtures") ? resolve(process.argv[process.argv.indexOf("--fixtures") + 1]) : null;
const verbose = process.argv.includes("--verbose");

const tmp = mkdtempSync(join(tmpdir(), "zptah-live-"));
process.env.TMPDIR = tmp; // the Worker's state goes here too
const { startServer } = await import(join(repo, "web/e2e/lib/server.ts"));
const { SoftActor } = await import(join(repo, "web/e2e/lib/soft-actor.ts"));
const { wranglerBin, wranglerConfig, webDir } = await import(join(repo, "web/e2e/lib/paths.ts"));

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const check = (condition, message) => {
  if (!condition) throw new Error(message);
};
async function until(what, probe, ms = 20_000, every = 50) {
  const end = Date.now() + ms;
  for (;;) {
    const value = await probe();
    if (value) return value;
    if (Date.now() > end) throw new Error(`timed out after ${ms / 1000} s: ${typeof what === "function" ? what() : what}`);
    await sleep(every);
  }
}

// --- Results ---

const results = [];
async function step(name, run) {
  const started = Date.now();
  let status = "pass";
  let note = "";
  try {
    note = (await run()) ?? "";
  } catch (error) {
    status = "FAIL";
    note = error instanceof Error ? error.message : String(error);
  }
  results.push({ name, status, note });
  console.log(`${status === "pass" ? "PASS" : "FAIL"} ${name} (${((Date.now() - started) / 1000).toFixed(1)} s)${note ? `: ${note}` : ""}`);
  return status === "pass";
}

// --- Processes ---

const children = new Set();
function start(command, args, options = {}) {
  const child = spawn(command, args, { stdio: ["pipe", "pipe", "pipe"], detached: true, ...options });
  children.add(child);
  const events = [];
  createInterface({ input: child.stdout }).on("line", (line) => {
    if (!line.startsWith("{")) return;
    const event = JSON.parse(line);
    events.push(event);
    child.emit("line", event);
  });
  let errors = "";
  child.stderr.on("data", (chunk) => (errors = (errors + chunk).slice(-4000)));
  child.stdin.on("error", () => {});
  const exited = new Promise((done) => child.on("exit", (code) => (children.delete(child), done(code))));
  return {
    child,
    events,
    exited,
    errors: () => errors,
    send: (line) => child.stdin.write(`${JSON.stringify(line)}\n`),
    async kill(signal = "SIGTERM") {
      try {
        process.kill(-child.pid, signal);
      } catch {
        // already gone
      }
      await exited;
    },
  };
}

// --- The phone: ios/core behind live_client ---

const phoneProcess = start(bin.client, []);
let serial = 0;
const replies = new Map();
const phones = new Map();
phoneProcess.child.on("line", (line) => {
  if (line.event) return phones.get(line.client)?.take(line);
  replies.get(line.id)?.(line);
  replies.delete(line.id);
});
async function core(op, fields = {}) {
  const id = ++serial;
  const reply = await new Promise((done) => {
    replies.set(id, done);
    phoneProcess.send({ id, op, ...fields });
  });
  if ("error" in reply) throw Object.assign(new Error(reply.error), { code: reply.code });
  return reply.ok;
}

/** One link of one device, with the same bookkeeping as AppModel and ChatModel. */
class Phone {
  constructor(name) {
    this.name = name;
    this.statuses = [];
    this.states = [];
    this.presence = [];
    this.watches = new Map();
    this.closed = new Map();
    phones.set(name, this);
  }
  get status() {
    return this.statuses.at(-1);
  }
  take(line) {
    if (verbose) console.log(`  ${this.name} ${line.at} ${line.event} ${JSON.stringify({ ...line, frame: undefined, update: undefined, event: undefined, client: undefined, at: undefined }).slice(0, 200)}`);
    if (line.event === "status") this.statuses.push(line);
    if (line.event === "state") this.states.push(line.state);
    if (line.event === "presence") this.presence.push(line.online);
    if (line.event === "watchClosed") this.closed.set(line.rid, line.error ?? "closed");
    if (line.event === "frame") {
      const watch = this.watches.get(line.rid) ?? { frames: [], bytes: 0, turns: [], broken: false };
      this.watches.set(line.rid, watch);
      watch.frames.push(line.frame);
      watch.bytes = Math.max(watch.bytes, line.bytes);
      if (!line.update) return void (watch.broken = true);
      for (const key of ["turns", "busy", "question", "approvals"]) if (line.update[key] !== null) watch[key] = line.update[key];
      if ("question" in line.frame && line.frame.question === null) watch.question = null;
    }
  }
  /** `commandId` repeats an earlier try, as AppModel does for a command whose answer was lost. */
  request(method, params = {}, commandId) {
    return core("request", { client: this.name, method, params, commandId });
  }
  async watch(conversationId, params = {}) {
    const rid = await core("watch", { client: this.name, method: "conversation.watch", params: { conversationId, tail: 40, ...params } });
    return { rid, live: await until("the first frame of a watch", () => this.watches.get(rid)) };
  }
  confirmed(permission, ms) {
    return until(() => `${this.name} confirmed, now ${JSON.stringify(this.status)}`, () => this.status?.status === "confirmed" && (!permission || this.status.permission === permission), ms);
  }
  reaches(status, ms) {
    return until(`${this.name} ${status}`, () => this.status?.status === status && this.status, ms).catch((error) => {
      throw new Error(`${error.message}; last status ${JSON.stringify(this.status)}`);
    });
  }
}

const refused = async (promise) => {
  try {
    await promise;
  } catch (error) {
    return error;
  }
  throw new Error("the request was accepted");
};
const codeOf = (error) => error.json?.error?.code ?? error.json?.code;
const textOf = (watch) => watch.turns.flatMap((turn) => turn.items).map((item) => item.text ?? "").join("\n");

// --- The run ---

let server;
let desktop;
const samples = {};
const data = join(tmp, "desktop");
const project = join(tmp, "example-site");
const environment = { ...process.env, HOME: join(tmp, "home"), MONOCODE_NATIVE_DATA_DIR: data, MONOCODE_CLAUDE_BINARY: join(repo, "ios/scripts/live/fake-claude.mjs"), LIVE_APP_CLI: bin.app, ZED_HEADLESS: "1" };
for (const name of ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "DISPLAY", "WAYLAND_DISPLAY", "ANTHROPIC_API_KEY", "CLAUDE_CONFIG_DIR"]) delete environment[name];

function database(file, use) {
  const db = new DatabaseSync(join(data, file));
  try {
    return use(db);
  } finally {
    db.close();
  }
}

/** A TCP hop to the Worker that can go silent without closing, like a phone that changed networks, or lose only what
 *  comes back. It gives the Worker its own address back in Host and Origin. */
async function hop(port) {
  const state = { dead: [], deaf: [], sockets: [] };
  const proxy = createServer((near) => {
    const far = createConnection(port, "127.0.0.1");
    const silent = () => state.dead.includes(near);
    state.sockets.push(near);
    const own = `localhost:${proxy.address().port}`;
    near.on("data", (chunk) => silent() || far.write(chunk.includes(own) ? chunk.toString("latin1").replaceAll(own, `localhost:${port}`) : chunk, "latin1"));
    far.on("data", (chunk) => silent() || state.deaf.includes(near) || near.write(chunk));
    for (const socket of [near, far]) socket.on("error", () => {}).on("close", () => silent() || (near.destroy(), far.destroy()));
  });
  await new Promise((done) => proxy.listen(0, "127.0.0.1", done));
  return {
    origin: `http://localhost:${proxy.address().port}`,
    /** The open connections go silent; new ones work. */
    drop: () => (state.dead = [...state.sockets]),
    /** What the phone sends still arrives; the answers do not. */
    loseAnswers: () => (state.deaf = [...state.sockets]),
    close: () => proxy.close(),
  };
}

async function main() {
  mkdirSync(environment.HOME);
  mkdirSync(project);
  writeFileSync(join(project, "README.md"), "# Example\n");
  for (const args of [["init", "-q", "-b", "main"], ["add", "."], ["-c", "user.name=Example", "-c", "user.email=example@example.com", "commit", "-qm", "Start"]]) spawnSync("git", args, { cwd: project, env: environment });

  let owner;
  let desktopId;
  let directory;
  const devices = {};
  const links = {};
  const api = async (method, path, body) => {
    const reply = await owner.call(method, path, body ? { body } : {});
    if (reply.status >= 300) throw Object.assign(new Error(`${method} ${path.replace(/[0-9a-f-]{36}/g, ":id")} answered ${reply.status}`), { status: reply.status, json: reply.json });
    return reply.json;
  };
  /** AppModel.open: grant, directory, pin, link. A device has one link at a time: they share the channel. */
  const connect = async (name, device = name, options = {}) => {
    if (links[device]) await core("close", { client: links[device] });
    delete links[device];
    const phone = new Phone(name);
    const { deviceId } = devices[device];
    if (!options.skipGrant) phone.grant = (await api("POST", `/api/desktops/${desktopId}/grants`, { deviceId })).grant?.state;
    await core("connect", { client: name, key: device, baseUrl: options.baseUrl ?? server.origin, desktopId, deviceId, desktopKey: options.desktopKey ?? directory.publicKey, cookie: options.cookie ?? owner.sessionCookie().value, rekeyAfterMessages: options.rekeyAfterMessages });
    links[device] = name;
    return phone;
  };
  const register = async (name) => {
    const key = await core("key", { key: name });
    const { deviceId } = await api("POST", "/api/devices", { name: "zptah on iPhone", publicKey: key.publicKey });
    devices[name] = { deviceId, fingerprint: key.fingerprint };
  };
  const serveHeadless = async () => {
    desktop = start(bin.headless, ["serve", "--data-dir", data], { env: environment });
    await until(() => `the desktop online (${desktop.errors()})`, () => desktop.events.some((e) => e.event === "online"), 30_000);
  };
  const confirm = async (name, permission) => {
    const { deviceId } = devices[name];
    // The desktop hears of the device at its handshake, a moment after the phone says "pending".
    await until(`${name} confirmed on the desktop`, async () => {
      desktop.send({ cmd: "approve", deviceId, permission });
      await sleep(300);
      return desktop.events.some((e) => e.event === "confirmed" && e.deviceId === deviceId);
    });
  };
  const sql = (command) => {
    const state = join(tmp, readdirSync(tmp).find((name) => name.startsWith("monoptah-e2e-")), "state");
    const run = spawnSync(wranglerBin, ["d1", "execute", "monoptah", "--local", "--persist-to", state, "-c", wranglerConfig, "--json", "--command", command], { cwd: webDir, encoding: "utf8", env: { ...process.env, WRANGLER_SEND_METRICS: "false" } });
    if (run.status !== 0) throw new Error(`local D1: ${run.stderr.slice(-300)}`);
  };

  const ready = await step("setup: local Worker, account, paired desktop", async () => {
    server = await startServer(join(tmp, "wrangler.log"));
    check(new URL(server.origin).hostname === "localhost", "the Worker is not local");
    owner = new SoftActor({ origin: server.origin, rpId: "localhost", ip: "198.51.100.20" });
    check((await owner.register(server.invite, "livetest")).status === 200, "the account was not created");
    const pair = start(bin.headless, ["pair", "--server", server.origin, "--data-dir", data, "--machine-name", "Example Desktop"], { env: environment });
    const started = await until("a pairing code", () => pair.events.find((e) => e.event === "pairing"));
    check((await owner.reauth()).status === 200, "re-auth failed");
    await api("POST", `/api/pair/${started.userCode}/approve`, {});
    check((await pair.exited) === 0, `pairing failed: ${pair.errors()}`);
    desktopId = pair.events.find((e) => e.event === "paired").desktopId;
    directory = await api("GET", `/api/desktops/${desktopId}`);
    await serveHeadless();
  });
  if (!ready) return;

  // --- 1. The scripted desktop ---

  let phone;
  let reader;
  await step("register the device key; the desktop key is new, then matches its pin", async () => {
    await register("phone");
    await register("reader");
    await register("spare");
    const key = { publicKey: directory.publicKey, fingerprint: directory.fingerprint };
    check((await core("pin", key)) === "New", "a first key is not New");
    check((await core("pin", { ...key, pinned: directory.publicKey })) === "Match", "the same key does not match");
  });
  await step("grant request, Noise handshake: pending until the desktop confirms", async () => {
    phone = await connect("phone");
    check(phone.grant === "pending", `the grant is ${phone.grant}`);
    await phone.reaches("pending");
    const error = await refused(phone.request("workspace.list"));
    check(error.code === "NotReady", `a pending device got ${error.code}`);
  });
  await step("confirm on the desktop with Control", async () => {
    await confirm("phone", "control");
    await phone.confirmed("control");
    check(phone.statuses.at(-2).status === "pending", `the link was rebuilt: ${phone.statuses.map((s) => s.status)}`);
  });
  await step("workspace.list", async () => {
    const list = await phone.request("workspace.list");
    check(list.projects.length === 1 && list.sessions[0].id === "e2e-session", "not the published catalog");
  });

  let watched;
  await step("watch a session; a sent message and its reply arrive live", async () => {
    watched = await phone.watch("e2e-session");
    await phone.request("conversation.send", { conversationId: "e2e-session", text: "Hello from the phone" });
    await until("the reply", () => textOf(watched.live).includes("Echo: Hello from the phone") && watched.live.busy === false);
    check(!watched.live.broken, "a frame could not be applied");
  });
  await step("cancel a running turn", async () => {
    await phone.request("conversation.send", { conversationId: "e2e-session", text: "Wait [hold]" });
    await until("busy", () => watched.live.busy === true);
    await phone.request("session.cancel", { conversationId: "e2e-session" });
    await until("not busy", () => watched.live.busy === false);
  });
  await step("large message: chunks out and chunks back", async () => {
    const text = `Big ${"đ🙂 0123456789 ".repeat(60_000)}end`;
    await phone.request("conversation.send", { conversationId: "e2e-session", text });
    await until("the large reply", () => watched.live.turns.at(-1)?.items.at(-1)?.text === `Echo: ${text}`, 60_000);
    return `${(Buffer.byteLength(text) / 1024 / 1024).toFixed(1)} MiB out, ${(watched.live.bytes / 1024 / 1024).toFixed(1)} MiB back`;
  });
  await step("read-only device: reads, but cannot send", async () => {
    reader = await connect("reader");
    await reader.reaches("pending");
    await confirm("reader", "read-only");
    await reader.confirmed("read");
    await reader.request("workspace.list");
    const error = await refused(reader.request("conversation.send", { conversationId: "e2e-session", text: "no" }));
    check(error.code === "read_only", `got ${error.code}: ${error.message}`);
  });
  await step("permission changed on the desktop reaches the phone", async () => {
    desktop.send({ cmd: "permission", deviceId: devices.reader.deviceId, permission: "control" });
    await reader.confirmed("control");
    desktop.send({ cmd: "permission", deviceId: devices.reader.deviceId, permission: "read-only" });
    await reader.confirmed("read");
  });

  /** ChatModel: the watch closes, the link comes back by itself, the chat watches again and works. */
  const comesBack = async (what, act, ms = 90_000) => {
    const before = phone.statuses.length;
    await act();
    const started = Date.now();
    await until(() => `the link back after ${what}; last status ${JSON.stringify(phone.status)}`, async () => {
      check(phone.status.status !== "stopped" && phone.status.status !== "needsLogin", `the link gave up after ${what}: ${JSON.stringify(phone.status)}`);
      return phone.statuses.length > before + 1 && phone.status.status === "confirmed";
    }, ms);
    const seconds = ((Date.now() - started) / 1000).toFixed(1);
    check(phone.closed.has(watched.rid), "the open watch was not closed");
    const id = watched.id ?? "e2e-session";
    watched = { ...(await phone.watch(id)), id };
    return `back after ${seconds} s`;
  };
  const works = async (text, id = "e2e-session") => {
    await phone.request("conversation.send", { conversationId: id, text });
    await until("the reply after the reconnect", () => textOf(watched.live).includes(`Echo: ${text}`));
  };
  await step("relay restart with an open watch", async () => {
    const note = await comesBack("a relay restart", () => server.restart());
    await until("the desktop back", async () => (await api("GET", `/api/desktops/${desktopId}`)).online, 60_000, 1500);
    await works("after the relay restart");
    return note;
  });
  await step("desktop quits and starts again (link idle in between)", async () => {
    const note = await comesBack("a desktop restart", async () => {
      desktop.send({ cmd: "quit" });
      await desktop.exited;
      await until("presence offline", () => phone.presence.at(-1) === false);
      await serveHeadless();
    });
    await works("after the desktop restart");
    return note;
  });
  await step("desktop killed; a request while it is away; it starts again", async () => {
    const note = await comesBack("a killed desktop", async () => {
      await desktop.kill("SIGKILL");
      await until("presence offline", () => phone.presence.at(-1) === false);
      const error = await refused(phone.request("workspace.list"));
      check(["SessionEnded", "NotReady", "timeout"].includes(error.code), `got ${error.code}`);
      await serveHeadless();
    });
    await works("after the kill");
    return note;
  });
  await step("a link opened while the desktop is away connects when it is back", async () => {
    desktop.send({ cmd: "quit" });
    await desktop.exited;
    const late = await connect("spare-late", "spare");
    await sleep(3000);
    check(!["stopped", "needsLogin"].includes(late.status.status), `gave up: ${JSON.stringify(late.status)}`);
    await serveHeadless();
    await late.reaches("pending", 45_000);
    await confirm("spare", "control");
    await late.confirmed("control");
    await phone.confirmed("control", 45_000);
  });
  await step("the network goes silent without a close: wake() notices and reconnects", async () => {
    const port = Number(new URL(server.origin).port);
    const network = await hop(port);
    const roaming = await connect("spare-roaming", "spare", { skipGrant: true, baseUrl: network.origin });
    await roaming.confirmed("control");
    network.drop();
    const before = roaming.statuses.length;
    const started = Date.now();
    await core("wake", { client: "spare-roaming" });
    await until("a new connection", () => roaming.statuses.length > before && roaming.status.status === "confirmed", 15_000);
    await roaming.request("workspace.list");
    return `back after ${((Date.now() - started) / 1000).toFixed(1)} s`;
  });
  await step("rekey: the desktop follows a phone that rekeys every 5 messages", async () => {
    const key = await connect("spare-rekey", "spare", { skipGrant: true, rekeyAfterMessages: 5 });
    await key.confirmed("control");
    for (let i = 0; i < 24; i++) await key.request("workspace.list");
    check(key.statuses.filter((s) => s.status === "confirmed").length === 1, "the link was rebuilt");
  });

  // --- 2. The zptah app itself ---

  const startApp = async () => {
    desktop = start(bin.app, ["--dev-data", "--cwd", project], { env: environment });
    await until(() => `the app online; ${desktop.errors().slice(-600)}`, async () => {
      check(desktop.child.exitCode === null, `the app exited: ${desktop.errors().slice(-600)}`);
      return (await api("GET", `/api/desktops/${desktopId}`)).online;
    }, 60_000, 1500);
  };
  const app = await step("the zptah app takes over the paired desktop, without a display", async () => {
    desktop.send({ cmd: "quit" });
    await desktop.exited;
    // The app makes its own database; the pairing (sealed, bound to this folder and its key file) is copied into it.
    const first = start(bin.app, ["--dev-data", "--cwd", project], { env: environment });
    await until(() => `the app's database; ${first.errors().slice(-600)}`, () => existsSync(join(data, "zptah.db.gpui.sqlite3")) && database("zptah.db.gpui.sqlite3", (db) => db.prepare("SELECT count(*) AS n FROM sqlite_master WHERE name = 'mobile_identity'").get().n), 30_000);
    await sleep(1000);
    await first.kill();
    const { table, rows } = database("store.db", (db) => ({ table: db.prepare("SELECT sql FROM sqlite_master WHERE name = 'mobile_identity'").get().sql, rows: db.prepare("SELECT * FROM mobile_identity").all() }));
    database("zptah.db.gpui.sqlite3", (db) => {
      db.exec(table.replace("CREATE TABLE ", "CREATE TABLE IF NOT EXISTS "));
      rows.forEach((row) => db.prepare("INSERT OR REPLACE INTO mobile_identity (account, nonce, ciphertext) VALUES (?, ?, ?)").run(row.account, row.nonce, row.ciphertext));
    });
    // The desktop's own toggle "Answer approvals from remote devices" (off by default).
    writeFileSync(join(data, "mobile-policy.json"), JSON.stringify({ remoteApprovals: true }));
    await startApp();
    await phone.confirmed("control", 60_000);
    samples.state = phone.states.at(-1);
    const list = await until("the project in the catalog", async () => {
      const list = await phone.request("workspace.list");
      return list.projects?.length ? list : null;
    });
    return `${list.projects.length} project, version ${samples.state.desktop?.version}`;
  });
  if (app) await appCases();

  async function appCases() {
    let session;
    const say = (text, id = session) => phone.request("conversation.send", { conversationId: id, text });
    await step("app: start a session, watch it, see the reply", async () => {
      const list = await phone.request("workspace.list");
      session = (await phone.request("session.start", { projectId: list.projects[0].id, text: "Say hello", harness: "claude" })).sessionId;
      watched = { ...(await phone.watch(session)), id: session };
      await until(() => `the reply in ${JSON.stringify(watched.live.turns).slice(-800)}`, () => textOf(watched.live).includes("Echo: Say hello") && watched.live.busy === false, 30_000);
      samples.snapshot = watched.live.frames[0];
      samples.turns = watched.live.turns;
    });
    await step("app: a long answer streams as changed turns", async () => {
      const before = watched.live.frames.length;
      await say("Write a lot [stream]");
      await until("the whole answer", () => textOf(watched.live).includes("Line 60: đang viết 🙂 a bit more text.") && watched.live.busy === false, 40_000);
      const frames = watched.live.frames.slice(before);
      check(!watched.live.broken, "a frame could not be applied");
      const read = await phone.request("conversation.read", { conversationId: session });
      check(JSON.stringify(read.turns.map((t) => t.items.map((i) => i.text))) === JSON.stringify(watched.live.turns.map((t) => t.items.map((i) => i.text))), "the streamed transcript differs from conversation.read");
      samples.patch = frames.find((frame) => frame.turns && frame.busy);
      samples.read = read;
      return `${frames.length} frames`;
    });
    await step("app: stop a running turn", async () => {
      await say("Wait [hold]");
      await until("busy", () => watched.live.busy === true && textOf(watched.live).includes("Working until you stop me."));
      await phone.request("session.cancel", { conversationId: session });
      await until("stopped", () => watched.live.busy === false);
    });
    const approval = async (text) => {
      await say(text);
      return await until(() => `an approval; ${JSON.stringify(watched.live.frames.at(-1)).slice(0, 400)}`, () => watched.live.approvals?.[0]);
    };
    const answer = (request, decision, from = phone) => from.request("session.answerApproval", { conversationId: session, requestId: request.requestId, decision });
    await step("app: an approval appears live, a read-only device cannot answer, Allow once works", async () => {
      const request = await approval("Deploy [approval]");
      samples.approval = watched.live.frames.findLast((frame) => frame.approvals?.length);
      check(await core("canAllow", { approval: request }), "the core does not offer Allow");
      // Only a desktop with hhoangg/zptah#348 sends a level; a deploy is not one it calls low.
      check(request.risk === undefined || request.risk === "high", `risk ${request.risk}`);
      samples.workspaceWaiting = await until("waiting in workspace.list", async () => {
        const list = await phone.request("workspace.list");
        return list.sessions.find((s) => s.id === session)?.waiting === "approval" ? list : null;
      });
      await reader.confirmed("read");
      const error = await refused(answer(request, "allow", reader));
      check(error.code === "read_only", `the read-only device got ${error.code}: ${error.message}`);
      await answer(request, "allow");
      await until("allowed", () => textOf(watched.live).includes("Decision: allowed") && watched.live.approvals?.length === 0);
      const again = await refused(answer(request, "deny"));
      return `a second answer is ${again.code}`;
    });
    await step("app: deny an approval", async () => {
      await answer(await approval("Deploy [approval]"), "deny");
      await until("denied", () => textOf(watched.live).includes("Decision: denied"));
    });
    await step("app: a computer-only approval refuses Allow and still takes Deny", async () => {
      const request = await approval("Deploy [long-approval]");
      samples.approvalCut = watched.live.frames.findLast((frame) => frame.approvals?.length);
      check(request.truncated === true, "the desktop did not cut the request");
      check(!(await core("canAllow", { approval: request })), "the core offers Allow");
      const error = await refused(answer(request, "allow"));
      check(error.code === "needs_desktop", `got ${error.code}: ${error.message}`);
      await answer(request, "deny");
      await until("no approval left", () => watched.live.approvals?.length === 0);
    });
    await step("app: only on a desktop with #348: an ordinary file edit is low", async () => {
      await until("idle", () => watched.live.busy === false);
      const request = await approval("Change a note [edit-approval]");
      if (request.risk !== undefined) {
        samples.approvalLow = watched.live.frames.findLast((frame) => frame.approvals?.length);
        check(request.risk === "low", `risk ${request.risk}: ${JSON.stringify(request)}`);
      }
      await answer(request, "deny");
      await until("no approval left", () => watched.live.approvals?.length === 0);
      return request.risk ?? "skipped: no risk level from this desktop";
    });
    await step("app: answer a question", async () => {
      await until("idle", () => watched.live.busy === false);
      await say("Ask me [question]");
      const question = await until("a question", () => watched.live.question);
      samples.question = watched.live.frames.findLast((frame) => frame.question);
      const [color, pages] = question.questions;
      check(color.header === undefined || (color.header === "Color" && pages.header === "Pages"), JSON.stringify(question));
      await phone.request("session.answerQuestion", { conversationId: session, requestId: question.requestId, reply: { kind: "answered", answers: { [color.id]: [], [pages.id]: pages.options.map((o) => o.id) }, custom: { [color.id]: "Orange, please" } } });
      await until(() => `the answers in ${textOf(watched.live).slice(-300)}`, () => /Answers: .*Orange, please.*Home.*Pricing/.test(textOf(watched.live)) && !watched.live.question);
    });
    await step("app: a command whose answer was lost runs once when it is sent again with its id", async () => {
      const network = await hop(Number(new URL(server.origin).port));
      const lossy = await connect("spare-lossy", "spare", { skipGrant: true, baseUrl: network.origin });
      await lossy.confirmed("control", 45_000);
      const send = [{ conversationId: session, text: "Only once please" }, "livetest-only-once"];
      network.loseAnswers();
      const lost = refused(lossy.request("conversation.send", ...send));
      await until("the reply on the other phone", () => textOf(watched.live).includes("Echo: Only once please") && watched.live.busy === false);
      const before = lossy.statuses.length;
      await core("wake", { client: "spare-lossy" });
      const error = await lost;
      check(["SessionEnded", "timeout"].includes(error.code), `the lost answer is ${error.code}: ${error.message}`);
      await until("the link back", () => lossy.statuses.length > before && lossy.status.status === "confirmed", 45_000);
      await lossy.request("conversation.send", ...send);
      await sleep(2000);
      const times = async () => (await phone.request("conversation.read", { conversationId: session })).turns.filter((turn) => turn.items.some((item) => item.text?.includes("Echo: Only once please"))).length;
      check((await times()) === 1, `it ran ${await times()} times`);
      const other = await refused(lossy.request("conversation.send", { ...send[0], text: "Something else" }, send[1]));
      return `lost as ${error.code}; the id with other words: ${other.message}`;
    });
    await step("app: a chat watched again from its first turn has no gap", async () => {
      const first = watched.live.turns[0].id;
      check(watched.live.turns.length > 3, "too few turns to tell");
      const short = await phone.watch(session, { tail: 2 });
      check(short.live.turns.length === 2 && short.live.turns[0].id !== first, `the tail alone starts at turn ${short.live.turns[0]?.id}`);
      const whole = await phone.watch(session, { tail: 2, from: first, incremental: true });
      check(JSON.stringify(whole.live.turns.map((t) => t.id)) === JSON.stringify(watched.live.turns.map((t) => t.id)), "turns are missing");
      const start = short.live.turns[0].id;
      const page = await phone.request("conversation.older", { conversationId: session, before: start, limit: 1 });
      check(page.turns.length === 1 && page.older === true, "no page before the tail");
      for (const { rid } of [short, whole]) await core("stopWatch", { client: "phone", rid });
      return `${whole.live.turns.length} turns`;
    });
    let mono;
    await step("app: create a Mono, watch its chat, send a message", async () => {
      mono = (await phone.request("mono.create")).monoId;
      const chat = await phone.watch(`mono:${mono}`);
      // A new Mono talks to Codex; the model sheet moves it to the fake Claude.
      const { current } = await phone.request("models.list", { conversationId: session });
      await phone.request("session.configure", { conversationId: `mono:${mono}`, harness: current.harness, model: current.model });
      await say("Hello Mono", `mono:${mono}`);
      await until(() => `the Mono's reply; ${JSON.stringify(chat.live.turns).slice(-600)}`, () => textOf(chat.live).includes("Echo:") && textOf(chat.live).includes("Hello Mono"), 40_000);
      samples.mono = chat.live.turns;
      await core("stopWatch", { client: "phone", rid: chat.rid });
    });
    await step("app: the other screens' reads", async () => {
      const reads = {
        models: ["models.list", { conversationId: session }],
        commands: ["commands.list", { conversationId: session }],
        health: ["host.health", {}],
        selection: ["device.selection", {}],
        usage: ["accounts.usage", { provider: "claude" }],
        workspace: ["workspace.list", {}],
        monoProfile: ["mono.profile", { monoId: mono }],
        browserApprovals: ["mono.browserApprovals", { monoId: mono }],
      };
      const failed = [];
      for (const [name, [method, params]] of Object.entries(reads)) {
        try {
          samples[name] = await phone.request(method, params);
        } catch (error) {
          failed.push(`${method}: ${error.code ?? error.message} ${error.message}`);
        }
      }
      check(failed.length === 0, failed.join("; "));
    });
    await pageCases({
      step, check, until, sleep, refused, samples, project, tmp, environment, mono,
      phone: () => phone,
      reader: () => reader,
      /** A second link whose answers can be lost: `lose` sends `call`, waits for `ran`, then lets the link come back. */
      async lossy(name) {
        const network = await hop(Number(new URL(server.origin).port));
        const lossy = await connect(name, "spare", { skipGrant: true, baseUrl: network.origin });
        await lossy.confirmed("control", 45_000);
        return {
          phone: lossy,
          async lose(ran, call) {
            network.loseAnswers();
            const lost = refused(lossy.request(...call));
            await ran();
            const before = lossy.statuses.length;
            await core("wake", { client: name });
            const error = await lost;
            check(["SessionEnded", "timeout"].includes(error.code), `the lost answer is ${error.code}: ${error.message}`);
            await until("the link back", () => lossy.statuses.length > before && lossy.status.status === "confirmed", 45_000);
          },
        };
      },
      /** Only the computer can turn the Chief on: its roster is edited while the app is closed. */
      async turnChiefOn(monoWithAction) {
        const note = await comesBack("turning the Chief on", async () => {
          await desktop.kill("SIGTERM");
          // The roster is a setting; where it is kept depends on the store the app opened.
          let found = 0;
          for (const file of readdirSync(data).filter((name) => /\.(db|sqlite3)$/.test(name))) {
            database(file, (db) => {
              for (const { name } of db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE '%setting%'").all()) {
                const row = db.prepare(`SELECT value FROM "${name}" WHERE key = 'mono-roster'`).get();
                if (!row) continue;
                const roster = JSON.parse(row.value);
                roster.chief = { ...roster.chief, enabled: true, allowWebSend: true, harness: "claude" };
                const mono = roster.monos.find((m) => m.id === monoWithAction);
                mono.quickActions = [{ id: "livetest-action", name: "Summarise", prompt: "Say the made-up summary" }];
                db.prepare(`UPDATE "${name}" SET value = ? WHERE key = 'mono-roster'`).run(JSON.stringify(roster));
                found++;
              }
            });
          }
          check(found, `no database holds the roster: ${readdirSync(data)}`);
          await startApp();
        });
        await until("the Chief", async () => (await phone.request("chief.profile")).enabled, 30_000);
        return note;
      },
    });
    await step("app: restarts while the phone watches; the chat goes on", async () => {
      const note = await comesBack("an app restart", async () => {
        await desktop.kill("SIGTERM");
        await startApp();
      });
      await until("the old turns", () => textOf(watched.live).includes("Echo: Say hello"));
      await works("after the app restart", session);
      return note;
    });
  }

  // --- 3. Losing access ---

  await step("a revoked session cookie: sign in again", async () => {
    // The spare phone is signed in with the same session. A new login on this browser ends the old session.
    const gone = await connect("spare-signed-out", "spare", { skipGrant: true });
    await gone.confirmed("control", 60_000);
    check((await owner.login()).status === 200, "login failed");
    await gone.reaches("needsLogin");
    await phone.reaches("needsLogin");
    phone = await connect("phone-again", "phone");
    await phone.confirmed("control");
  });
  await step("a cookie that expires while connected: sign in again", async () => {
    const soon = await connect("spare-expiring", "spare", { skipGrant: true });
    await soon.confirmed("control");
    const expires = Math.floor(Date.now() / 1000) + 10;
    sql(`UPDATE sessions SET expires_at = ${expires}`);
    // The relay learned the old expiry when the link opened, so the link opens again with the new one.
    const again = await connect("spare-expiring-2", "spare", { skipGrant: true });
    await again.confirmed("control");
    await sleep(Math.max(0, expires * 1000 - Date.now()) + 1500);
    await again.request("workspace.list").catch(() => {});
    await again.reaches("needsLogin");
    const late = await connect("spare-expired", "spare", { skipGrant: true });
    await late.reaches("needsLogin");
    check((await owner.login()).status === 200, "login failed");
    phone = await connect("phone-third", "phone");
    await phone.confirmed("control");
  });
  await step("a changed desktop key: the pin refuses it, and a link to it never opens", async () => {
    const other = await core("key", { key: "other-desktop" });
    check((await core("pin", { publicKey: other.publicKey, fingerprint: other.fingerprint, pinned: directory.publicKey })) === "Changed", "the pin accepted another key");
    check((await core("pin", { publicKey: other.publicKey, fingerprint: directory.fingerprint })) === "Invalid", "a key with a wrong fingerprint passed");
    const wrong = await connect("spare-wrong-key", "spare", { desktopKey: other.publicKey, skipGrant: true });
    const status = await wrong.reaches("stopped");
    check(!wrong.statuses.some((s) => s.status === "confirmed"), "it was confirmed");
    return status.message;
  });
  await step("a grant revoked from the account stops the link and a new one", async () => {
    await api("PUT", `/api/desktops/${desktopId}/grants/${devices.phone.deviceId}`, { state: "revoked" });
    const status = await phone.reaches("stopped");
    const again = await connect("phone-revoked", "phone", { skipGrant: true });
    const refusal = await again.reaches("stopped");
    // What GrantAnswer reads as revoked.
    const grant = await refused(api("POST", `/api/desktops/${desktopId}/grants`, { deviceId: devices.phone.deviceId }));
    check(grant.status === 409 && codeOf(grant) === "conflict", `asking again answered ${grant.status} ${codeOf(grant)}`);
    return `${status.reason}: ${status.message}; then ${refusal.reason}`;
  });
  await step("a phone forgotten by the account: 404 with the computer still listed, then access as a new device", async () => {
    check((await owner.login()).status === 200, "login failed");
    await api("DELETE", `/api/devices/${devices.spare.deviceId}`);
    const grant = await refused(api("POST", `/api/desktops/${desktopId}/grants`, { deviceId: devices.spare.deviceId }));
    check(grant.status === 404, `asking again answered ${grant.status} ${codeOf(grant)}`);
    check((await api("GET", `/api/desktops/${desktopId}`)).publicKey === directory.publicKey, "the computer is gone too");
    const old = devices.spare.deviceId;
    await register("spare");
    check(devices.spare.deviceId !== old, "the same device came back");
    const asks = await connect("spare-new", "spare");
    check(asks.grant === "pending", `the grant is ${asks.grant}`);
  });
  await step("a device revoked on the desktop is told so and stops", async () => {
    await desktop.kill("SIGTERM");
    await serveHeadless();
    const last = await connect("reader-last", "reader", { skipGrant: true });
    await last.confirmed("read", 45_000);
    desktop.send({ cmd: "revoke", deviceId: devices.reader.deviceId });
    const status = await last.reaches("stopped");
    await sleep(3000);
    check(last.status.status === "stopped", `then ${JSON.stringify(last.status)}`);
    return `${status.reason}: ${last.status.message}`;
  });
}

let crashed;
try {
  await main();
} catch (error) {
  crashed = error;
  console.log(`FAIL the run stopped: ${error.stack}`);
}
if (fixtures && !crashed) {
  mkdirSync(fixtures, { recursive: true });
  const text = JSON.stringify(samples);
  if (VAULT_VALUES.some((value) => text.includes(value))) throw new Error("a vault value is in the samples");
  for (const [name, value] of Object.entries(anonymise(samples, { tmp, project }))) writeFileSync(join(fixtures, `${name}.json`), `${JSON.stringify(value, null, 1)}\n`);
  console.log(`samples: ${fixtures}`);
}
for (const child of children) {
  try {
    process.kill(-child.pid, "SIGKILL");
  } catch {
    // already gone
  }
}
await server?.stop();
if (process.env.LIVE_KEEP !== "1") rmSync(tmp, { recursive: true, force: true });
const failed = results.filter((r) => r.status !== "pass");
console.log(`\n${results.length - failed.length} passed, ${failed.length} failed`);
process.exit(failed.length || crashed ? 1 : 0);
