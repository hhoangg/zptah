#!/usr/bin/env node
// A stand-in for the Claude Code CLI, for ios/scripts/test-live.sh. It speaks the part of the stream-json protocol
// the desktop uses (crates/monocode-core/src/provider.rs), so real approval and question cards appear without a
// model, an account or the network. The last message decides what happens:
//   [hold]            works until it is stopped
//   [stream]          a long answer in many small pieces
//   [approval]        asks to run a command, then says what was decided
//   [edit-approval]   asks to change a file inside the project
//   [long-approval]   the same with a command too long for a phone (the desktop cuts it)
//   [question]        asks a question with options, then repeats the answer
//   [app:NAME {...}]  runs the app action NAME with that input, as a Mono or the Chief does, and says what it got
//   anything else     answers "Echo: ..." after a tool call
import { spawnSync } from "node:child_process";
import { createInterface } from "node:readline";

const args = process.argv.slice(2);
if (!args.includes("stream-json")) {
  // `claude --version`, `claude auth status`, `claude mcp list`, ...
  if (args.includes("--version") || args.includes("-v")) console.log("2.1.50 (Claude Code)");
  else if (args[0] === "auth") console.log(JSON.stringify({ loggedIn: true, authMethod: "none" }));
  process.exit(0);
}

const flag = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
const session = flag("--resume") ?? flag("--session-id") ?? "00000000-0000-4000-8000-000000000001";
const model = flag("--model") ?? "claude-test";
const out = (line) => process.stdout.write(`${JSON.stringify({ session_id: session, parent_tool_use_id: null, ...line })}\n`);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const waiting = new Map();
let serial = 0;
let stopTurn = null;

/** Asks the desktop and waits for its `control_response`. */
function ask(tool, input) {
  const id = `ask-${process.pid}-${++serial}`;
  out({ type: "control_request", request_id: id, request: { subtype: "can_use_tool", tool_name: tool, input } });
  return new Promise((resolve) => waiting.set(id, resolve));
}

async function say(text, piece = 40, pause = 0) {
  out({ type: "stream_event", event: { type: "message_start", message: { id: `m${++serial}` } } });
  for (let at = 0; at < text.length; at += piece) {
    out({ type: "stream_event", event: { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: text.slice(at, at + piece) } } });
    if (pause) await sleep(pause);
  }
  out({ type: "assistant", message: { role: "assistant", content: [{ type: "text", text }], usage: { input_tokens: 1200, output_tokens: 80 } } });
}

function useTool(name, input) {
  const id = `tool-${process.pid}-${++serial}`;
  out({ type: "assistant", message: { role: "assistant", content: [{ type: "tool_use", id, name, input }] } });
  return (content, isError = false) => out({ type: "user", message: { role: "user", content: [{ type: "tool_result", tool_use_id: id, content, is_error: isError }] } });
}

async function turn(text) {
  let stopped = false;
  const stop = new Promise((resolve) => (stopTurn = () => ((stopped = true), resolve())));
  out({ type: "system", subtype: "init", model, tools: [], mcp_servers: [] });
  const work = async () => {
    const action = text.match(/\[app:([A-Za-z.]+) (\{.*\})\]/);
    if (text.startsWith("You write concise git commit messages")) {
      await say(JSON.stringify({ subject: "Update the example files", body: "" }));
    } else if (action) {
      const run = spawnSync(process.env.LIVE_APP_CLI, ["app", action[1], "--json", action[2]], { encoding: "utf8", timeout: 20_000 });
      await say(`App ${action[1]}: ${run.status === 0 ? run.stdout.trim().slice(0, 3000) : `failed ${run.stderr.trim().slice(0, 500)}`}`);
    } else if (text.includes("[hold]")) {
      await say("Working until you stop me.");
      await stop;
    } else if (text.includes("[stream]")) {
      await say(Array.from({ length: 60 }, (_, i) => `Line ${i + 1}: đang viết 🙂 a bit more text.`).join("\n"), 24, 40);
    } else if (text.includes("[edit-approval]")) {
      const input = { file_path: `${process.cwd()}/notes.txt`, old_string: "one", new_string: "two" };
      const finish = useTool("Edit", input);
      const reply = await ask("Edit", input);
      finish(reply?.behavior === "allow" ? "Changed" : "Denied by the user", reply?.behavior !== "allow");
      await say("The note was handled.");
    } else if (text.includes("approval]")) {
      const long = text.includes("[long-approval]");
      const command = long ? `echo ${"example ".repeat(400)}` : "npm run deploy -- --dry-run";
      const finish = useTool("Bash", { command, description: "Deploy the example site" });
      const reply = await ask("Bash", { command, description: "Deploy the example site" });
      const allowed = reply?.behavior === "allow";
      finish(allowed ? "Dry run finished" : "Denied by the user", !allowed);
      await say(`Decision: ${allowed ? "allowed" : "denied"}`);
    } else if (text.includes("[question]")) {
      const questions = [
        { question: "Which color should the button have?", header: "Color", multiSelect: false, options: [{ label: "Green", description: "Like the logo" }, { label: "Blue", description: "Like the links" }] },
        { question: "Which pages need it?", header: "Pages", multiSelect: true, options: [{ label: "Home", description: "" }, { label: "Pricing", description: "" }] },
      ];
      const reply = await ask("AskUserQuestion", { questions });
      await say(reply?.behavior === "allow" ? `Answers: ${JSON.stringify(reply.updatedInput?.answers ?? {})}` : "Answers: skipped");
    } else {
      useTool("Read", { file_path: "README.md" })("# Example");
      // The desktop may put its own notes before the message.
      await say(`Echo: ${text.split("\n\n").at(-1)}`);
    }
  };
  await Promise.race([work(), stop]);
  stopTurn = null;
  out(
    stopped
      ? { type: "result", subtype: "error_during_execution", is_error: false, num_turns: 1, result: "", usage: { input_tokens: 1, output_tokens: 1 } }
      : { type: "result", subtype: "success", is_error: false, num_turns: 1, result: "", usage: { input_tokens: 1200, output_tokens: 80 }, modelUsage: { [model]: { contextWindow: 200000 } } },
  );
}

const plain = (content) => (typeof content === "string" ? content : (content ?? []).filter((b) => b.type === "text").map((b) => b.text).join("\n"));
let queue = Promise.resolve();
createInterface({ input: process.stdin }).on("line", (line) => {
  let message;
  try {
    message = JSON.parse(line);
  } catch {
    return;
  }
  if (message.type === "control_request") {
    out({ type: "control_response", response: { subtype: "success", request_id: message.request_id, response: {} } });
    if (message.request?.subtype === "interrupt") stopTurn?.();
  } else if (message.type === "control_response") {
    waiting.get(message.response?.request_id)?.(message.response?.response);
    waiting.delete(message.response?.request_id);
  } else if (message.type === "user") {
    if (message.uuid) out({ type: "user", isReplay: true, uuid: message.uuid, message: message.message });
    queue = queue.then(() => turn(plain(message.message?.content)));
  }
}).on("close", () => void queue.then(() => process.exit(0)));
